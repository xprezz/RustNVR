//! Check for new versions: the latest release published on the watched
//! repository (`[updates] repository`, or `updates.ui.toml`) is compared with
//! the running version. Nothing is downloaded here: the interface shows the
//! release notes and how to update (Docker or systemd); an installation made
//! by `install.sh` can also be updated from the interface, by root (see
//! `rustnvr_api::self_update`).

use super::Shared;
use base64::Engine as _;
use rustnvr_api::ControlError;
use rustnvr_api::dto::UpdateStatus;
use rustnvr_core::config::{
    MANAGED_UPDATES_FILE, UpdatesConfig, is_newer_version, latest_release_api, tag_release_api,
};
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

/// First check after startup (the web interface is up by then).
const FIRST_CHECK: Duration = Duration::from_secs(30);
/// Then one check every…
const CHECK_INTERVAL: Duration = Duration::from_secs(12 * 3600);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// Longest release notes kept.
const MAX_NOTES: usize = 20_000;

/// The running version.
fn current() -> String {
    rustnvr_core::release_version().to_owned()
}

/// How this RustNVR runs, for the installation instructions.
pub(super) fn install_kind() -> &'static str {
    #[cfg(windows)]
    {
        "windows"
    }
    #[cfg(not(windows))]
    {
        if Path::new("/.dockerenv").exists() {
            "docker"
        } else if std::env::var_os("INVOCATION_ID").is_some() {
            // Set by systemd for the processes of a service.
            "systemd"
        } else {
            "other"
        }
    }
}

/// Latest release, as given by Gitea, Forgejo and GitHub.
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    html_url: Option<String>,
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

/// One downloadable file attached to a release.
#[derive(Deserialize)]
struct ReleaseAsset {
    name: String,
    browser_download_url: String,
}

/// Pinned Ed25519 publisher public key (32 bytes, hex-encoded) for authenticating
/// Windows release installers before executing them. Forks can override at
/// compile time via `RUSTNVR_UPDATE_PUBLIC_KEY`.
const DEFAULT_UPDATE_PUBLIC_KEY_HEX: &str =
    "91a67277c010921957a03f24ca42c50645e1b7f903c92806ee0eca6682e5d459";

/// Maximum accepted installer download size (256 MiB).
#[cfg(windows)]
const MAX_INSTALLER_BYTES: u64 = 256 * 1024 * 1024;

/// Maximum accepted signature file size (4 KiB).
#[cfg(windows)]
const MAX_SIG_BYTES: usize = 4 * 1024;

/// Prevents overlapping Windows in-app update tasks within this process.
#[cfg(windows)]
static WINDOWS_UPDATE_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Decodes the pinned 32-byte Ed25519 publisher public key.
fn pinned_update_public_key() -> Result<[u8; 32], String> {
    let hex = option_env!("RUSTNVR_UPDATE_PUBLIC_KEY")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(DEFAULT_UPDATE_PUBLIC_KEY_HEX);
    decode_hex_32(hex)
}

fn decode_hex_32(hex: &str) -> Result<[u8; 32], String> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return Err("invalid pinned update public key length".to_owned());
    }
    let mut out = [0u8; 32];
    for (i, chunk) in bytes.as_chunks::<2>().0.iter().enumerate() {
        let s = std::str::from_utf8(chunk).map_err(|_| "invalid hex in public key")?;
        out[i] = u8::from_str_radix(s, 16).map_err(|_| "invalid hex in public key")?;
    }
    Ok(out)
}

/// Canonical message signed by the release workflow for a Windows installer.
fn signature_payload(tag: &str, filename: &str, sha256_hex: &str) -> String {
    format!("rustnvr-windows-update-v1\n{tag}\n{filename}\n{sha256_hex}\n")
}

/// Verifies the base64-encoded Ed25519 signature over the canonical payload
/// using the pinned publisher public key.
fn verify_update_signature(
    public_key: &[u8; 32],
    tag: &str,
    filename: &str,
    sha256_hex: &str,
    sig_text: &str,
) -> Result<(), String> {
    let sig_b64 = sig_text.trim();
    if sig_b64.is_empty() {
        return Err("publisher signature file is empty".to_owned());
    }
    let sig_bytes = base64::engine::general_purpose::STANDARD
        .decode(sig_b64)
        .map_err(|_| "publisher signature is not valid base64".to_owned())?;
    if sig_bytes.len() != 64 {
        return Err(format!(
            "publisher signature has unexpected length ({} bytes, expected 64)",
            sig_bytes.len()
        ));
    }
    let payload = signature_payload(tag, filename, &sha256_hex.to_ascii_lowercase());
    let key = ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, public_key);
    key.verify(payload.as_bytes(), &sig_bytes).map_err(|_| {
        "publisher Ed25519 signature verification failed: refusing to execute untrusted installer"
            .to_owned()
    })
}

/// Starts an in-app update to `version` on Windows.
#[cfg(not(windows))]
pub(super) async fn install(
    _shared: &Arc<Shared>,
    _version: String,
) -> Result<UpdateStatus, ControlError> {
    Err(ControlError::Invalid(
        "Windows in-app updater is only available on Windows".into(),
    ))
}

/// Starts an authenticated in-app update to `version` on Windows.
#[cfg(windows)]
pub(super) async fn install(
    shared: &Arc<Shared>,
    version: String,
) -> Result<UpdateStatus, ControlError> {
    let running_ver = current();
    if !is_newer_version(&version, &running_ver) {
        return Err(ControlError::Invalid(format!(
            "version {version} is not newer than the running version {running_ver}"
        )));
    }
    let exe_path = std::env::current_exe()
        .map_err(|e| ControlError::Internal(format!("cannot locate rustnvr.exe: {e}")))?;
    let install_dir = exe_path
        .parent()
        .ok_or_else(|| ControlError::Internal("cannot determine installation folder".into()))?
        .to_path_buf();
    if !install_dir.join("unins000.exe").is_file() {
        return Err(ControlError::Invalid(
            "in-app updates are only available for installations made with the Windows installer (setup.exe); for a portable zip installation, download and extract the new archive manually".into(),
        ));
    }
    let config_path = shared.config_file.clone().ok_or_else(|| {
        ControlError::Invalid(
            "cannot determine configuration file path to relaunch RustNVR after updating".into(),
        )
    })?;
    let need_elevation = !can_write_dir(&install_dir);
    if need_elevation && is_non_interactive_session() {
        return Err(ControlError::Invalid(
            "RustNVR is installed in a protected folder that requires UAC elevation, but this process is running in a non-interactive service session. Please run the Windows installer locally as an administrator.".into(),
        ));
    }
    let config = shared
        .updates
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let repository = config
        .watched()
        .ok_or_else(|| ControlError::Invalid("update checking is disabled".into()))?
        .to_owned();

    if WINDOWS_UPDATE_ACTIVE.swap(true, Ordering::SeqCst) {
        return Err(ControlError::Invalid(
            "an update is already in progress".into(),
        ));
    }

    let state_dir = shared.data_dir.join("update-state");
    if let Err(e) = write_update_state(&state_dir, "running", &version, "Downloading update...") {
        WINDOWS_UPDATE_ACTIVE.store(false, Ordering::SeqCst);
        return Err(ControlError::Internal(format!(
            "cannot write update state: {e}"
        )));
    }

    let shared_bg = shared.clone();
    let version_bg = version.clone();
    tokio::spawn(async move {
        if let Err(err) = run_windows_update(
            &shared_bg,
            &config,
            &repository,
            &version_bg,
            &install_dir,
            &state_dir,
            &config_path,
            need_elevation,
        )
        .await
        {
            warn!(version = %version_bg, error = %err, "Windows in-app update failed");
            let _ = write_update_state(&state_dir, "failed", &version_bg, &err);
            WINDOWS_UPDATE_ACTIVE.store(false, Ordering::SeqCst);
        }
    });

    let status = shared
        .api
        .get()
        .map(|api| api.update_status())
        .unwrap_or_default();
    Ok(status)
}

#[cfg(windows)]
fn can_write_dir(dir: &Path) -> bool {
    let probe = dir.join(format!(".rustnvr-write-probe-{}", std::process::id()));
    match OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

#[cfg(windows)]
fn is_non_interactive_session() -> bool {
    std::env::var("SESSIONNAME")
        .ok()
        .is_some_and(|s| s.eq_ignore_ascii_case("Services"))
}

#[cfg(windows)]
fn write_update_state(
    state_dir: &Path,
    state: &str,
    version: &str,
    log_line: &str,
) -> io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let status_text = format!("state={state}\nversion={version}\nat={now}\n");
    let tmp = state_dir.join("status.tmp");
    std::fs::write(&tmp, status_text)?;
    std::fs::rename(&tmp, state_dir.join("status"))?;
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(state_dir.join("log"))?;
    writeln!(log, "[{now}] {state}: {log_line}")?;
    Ok(())
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
async fn run_windows_update(
    shared: &Arc<Shared>,
    config: &UpdatesConfig,
    repository: &str,
    version: &str,
    install_dir: &Path,
    state_dir: &Path,
    config_path: &Path,
    need_elevation: bool,
) -> Result<(), String> {
    let public_key = pinned_update_public_key()?;
    let api = tag_release_api(repository, version)?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(300))
        .user_agent(format!("RustNVR/{}", rustnvr_core::release_version()))
        .build()
        .map_err(|e| e.to_string())?;

    let mut req = client.get(&api).header("Accept", "application/json");
    if let Some(name) = &config.token_env {
        let token =
            std::env::var(name).map_err(|_| format!("environment variable {name:?} is not set"))?;
        let scheme = if api.starts_with("https://api.github.com/") {
            "Bearer"
        } else {
            "token"
        };
        req = req.header("Authorization", format!("{scheme} {token}"));
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("cannot fetch release metadata for {version}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "release {version} could not be fetched (HTTP {})",
            resp.status().as_u16()
        ));
    }
    let (body, cut) = super::webhooks::read_capped(resp, 1 << 20)
        .await
        .map_err(|e| format!("unreadable release metadata: {e}"))?;
    if cut {
        return Err("release metadata response is too large".to_owned());
    }
    let release: Release =
        serde_json::from_slice(&body).map_err(|e| format!("invalid release metadata JSON: {e}"))?;
    if release.tag_name != version {
        return Err(format!(
            "release tag mismatch: expected {version}, got {}",
            release.tag_name
        ));
    }

    let ver_clean = version.trim_start_matches(['v', 'V']);
    let installer_name = format!("rustnvr-{ver_clean}-windows-x86_64-setup.exe");
    let sig_name = format!("{installer_name}.sig");

    let installer_asset = release
        .assets
        .iter()
        .find(|a| a.name == installer_name)
        .ok_or_else(|| format!("release {version} does not contain {installer_name}"))?;
    let sig_asset = release
        .assets
        .iter()
        .find(|a| a.name == sig_name)
        .ok_or_else(|| {
            format!(
                "release {version} is missing publisher signature {sig_name}; refusing to run an unauthenticated installer"
            )
        })?;

    if !installer_asset.browser_download_url.starts_with("https://")
        || !sig_asset.browser_download_url.starts_with("https://")
    {
        return Err("refusing non-HTTPS download URL for update assets".to_owned());
    }

    let _ = write_update_state(
        state_dir,
        "running",
        version,
        &format!("Downloading {installer_name} and signature..."),
    );

    let sig_resp = client
        .get(&sig_asset.browser_download_url)
        .send()
        .await
        .map_err(|e| format!("cannot download {sig_name}: {e}"))?;
    if !sig_resp.status().is_success() {
        return Err(format!(
            "cannot download {sig_name} (HTTP {})",
            sig_resp.status().as_u16()
        ));
    }
    let (sig_bytes, sig_cut) = super::webhooks::read_capped(sig_resp, MAX_SIG_BYTES)
        .await
        .map_err(|e| format!("cannot read {sig_name}: {e}"))?;
    if sig_cut {
        return Err(format!("{sig_name} is unexpectedly large"));
    }
    let sig_text =
        String::from_utf8(sig_bytes).map_err(|_| format!("{sig_name} is not valid UTF-8"))?;

    let staging_dir = state_dir.join("staging");
    std::fs::create_dir_all(&staging_dir)
        .map_err(|e| format!("cannot create staging directory: {e}"))?;
    let staged_exe = staging_dir.join(&installer_name);

    let mut exe_resp = client
        .get(&installer_asset.browser_download_url)
        .send()
        .await
        .map_err(|e| format!("cannot download {installer_name}: {e}"))?;
    if !exe_resp.status().is_success() {
        return Err(format!(
            "cannot download {installer_name} (HTTP {})",
            exe_resp.status().as_u16()
        ));
    }

    let mut file = std::fs::File::create(&staged_exe)
        .map_err(|e| format!("cannot create {}: {e}", staged_exe.display()))?;
    let mut hasher = ring::digest::Context::new(&ring::digest::SHA256);
    let mut total: u64 = 0;
    while let Some(chunk) = exe_resp
        .chunk()
        .await
        .map_err(|e| format!("error while downloading {installer_name}: {e}"))?
    {
        total = total.saturating_add(chunk.len() as u64);
        if total > MAX_INSTALLER_BYTES {
            drop(file);
            let _ = std::fs::remove_file(&staged_exe);
            return Err("installer download exceeds maximum allowed size".to_owned());
        }
        hasher.update(&chunk);
        file.write_all(&chunk)
            .map_err(|e| format!("cannot write {}: {e}", staged_exe.display()))?;
    }
    file.sync_all()
        .map_err(|e| format!("cannot flush {}: {e}", staged_exe.display()))?;
    drop(file);

    let digest = hasher.finish();
    let sha256_hex: String = digest.as_ref().iter().map(|b| format!("{b:02x}")).collect();

    if let Err(e) = verify_update_signature(
        &public_key,
        version,
        &installer_name,
        &sha256_hex,
        &sig_text,
    ) {
        let _ = std::fs::remove_file(&staged_exe);
        return Err(e);
    }

    let _ = write_update_state(
        state_dir,
        "running",
        version,
        "Publisher Ed25519 signature verified. Stopping RustNVR and running installer...",
    );

    let helper_script = state_dir.join("apply-update.ps1");
    std::fs::write(&helper_script, WINDOWS_APPLY_SCRIPT)
        .map_err(|e| format!("cannot write update helper script: {e}"))?;

    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-File",
    ])
    .arg(&helper_script)
    .arg("-ParentPid")
    .arg(std::process::id().to_string())
    .arg("-InstallerPath")
    .arg(&staged_exe)
    .arg("-InstallDir")
    .arg(install_dir)
    .arg("-StateDir")
    .arg(state_dir)
    .arg("-TargetVersion")
    .arg(version)
    .arg("-ConfigPath")
    .arg(config_path);
    if need_elevation {
        cmd.arg("-Elevate");
    }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot launch update helper: {e}"))?;

    if let Some(api) = shared.api.get() {
        api.request_power_action(rustnvr_api::power::PowerAction::Stop);
    }
    Ok(())
}

/// Detached PowerShell helper that waits for RustNVR to exit, runs the
/// authenticated Inno Setup installer in-place (preserving config, recordings,
/// and component choices such as FFmpeg), verifies the installed binary version,
/// writes truthful status/log, and relaunches RustNVR with its original config.
#[cfg(windows)]
const WINDOWS_APPLY_SCRIPT: &str = r#"param(
    [Parameter(Mandatory = $true)][int]$ParentPid,
    [Parameter(Mandatory = $true)][string]$InstallerPath,
    [Parameter(Mandatory = $true)][string]$InstallDir,
    [Parameter(Mandatory = $true)][string]$StateDir,
    [Parameter(Mandatory = $true)][string]$TargetVersion,
    [Parameter(Mandatory = $true)][string]$ConfigPath,
    [switch]$Elevate
)

$ErrorActionPreference = "Stop"
$StatusPath = Join-Path $StateDir "status"
$LogPath = Join-Path $StateDir "log"

function Write-State([string]$State, [string]$Message) {
    $now = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
    $tmp = "$StatusPath.tmp"
    [System.IO.File]::WriteAllText($tmp, "state=$State`nversion=$TargetVersion`nat=$now`n", (New-Object System.Text.UTF8Encoding($false)))
    Move-Item -LiteralPath $tmp -Destination $StatusPath -Force
    Add-Content -LiteralPath $LogPath -Value "[$now] $State: $Message" -Encoding UTF8
}

function Start-RustNvr() {
    $exe = Join-Path $InstallDir "rustnvr.exe"
    $ffmpegDir = Join-Path $InstallDir "ffmpeg"
    if (Test-Path -LiteralPath (Join-Path $ffmpegDir "ffmpeg.exe")) {
        $env:PATH = "$ffmpegDir;$env:PATH"
    }
    Start-Process -FilePath $exe -ArgumentList @("run", "-c", $ConfigPath) -WorkingDirectory $InstallDir -WindowStyle Hidden
}

try {
    # Wait up to 30 seconds for the running rustnvr.exe to exit cleanly.
    $exited = $false
    for ($i = 0; $i -lt 60; $i++) {
        if (-not (Get-Process -Id $ParentPid -ErrorAction SilentlyContinue)) {
            $exited = $true
            break
        }
        Start-Sleep -Milliseconds 500
    }
    if (-not $exited) {
        Write-State "failed" "Timed out waiting for RustNVR (PID $ParentPid) to stop before installing."
        exit 1
    }

    $args = @(
        "/VERYSILENT",
        "/SUPPRESSMSGBOXES",
        "/NORESTART",
        "/CLOSEAPPLICATIONS",
        "/DIR=$InstallDir"
    )
    if ($Elevate) {
        $args += "/ALLUSERS"
        $proc = Start-Process -FilePath $InstallerPath -ArgumentList $args -Verb RunAs -Wait -PassThru
    } else {
        $args += "/CURRENTUSER"
        $proc = Start-Process -FilePath $InstallerPath -ArgumentList $args -Wait -PassThru
    }

    if ($proc.ExitCode -ne 0) {
        Write-State "failed" "Windows installer exited with code $($proc.ExitCode)."
        Start-RustNvr
        exit 1
    }

    $exe = Join-Path $InstallDir "rustnvr.exe"
    $reported = (& $exe --version 2>&1 | Out-String).Trim()
    $expected = $TargetVersion.TrimStart('v', 'V')
    if ($reported -notmatch [regex]::Escape($expected)) {
        Write-State "failed" "Installed binary reported '$reported' instead of expected '$expected'."
        Start-RustNvr
        exit 1
    }

    Write-State "done" "Updated to $TargetVersion ($reported)."
    Start-RustNvr
} catch {
    Write-State "failed" "Update failed: $($_.Exception.Message)"
    try { Start-RustNvr } catch {}
    exit 1
} finally {
    Remove-Item -LiteralPath $InstallerPath -Force -ErrorAction SilentlyContinue
}
"#;

/// Asks the forge for the latest release of `config.repository`.
/// `Ok(None)`: nothing published yet.
async fn latest(config: &UpdatesConfig, repository: &str) -> Result<Option<Release>, String> {
    let api = latest_release_api(repository)?;
    let client = reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .user_agent(format!("RustNVR/{}", rustnvr_core::release_version()))
        .build()
        .map_err(|e| e.to_string())?;
    let mut request = client.get(&api).header("Accept", "application/json");
    if let Some(name) = &config.token_env {
        let token =
            std::env::var(name).map_err(|_| format!("environment variable {name:?} is not set"))?;
        let scheme = if api.starts_with("https://api.github.com/") {
            "Bearer"
        } else {
            "token"
        };
        request = request.header("Authorization", format!("{scheme} {token}"));
    }
    let response = request
        .send()
        .await
        .map_err(|e| format!("repository unreachable: {e}"))?;
    match response.status().as_u16() {
        200 => {}
        404 => return Ok(None),
        401 | 403 => {
            return Err(
                "access denied by the repository (for a private repository, set a token via updates.token_env)"
                    .to_owned(),
            );
        }
        code => return Err(format!("unexpected response from the repository ({code})")),
    }
    // A release description is a few KiB; 1 MiB leaves plenty of room.
    let (body, cut) = super::webhooks::read_capped(response, 1 << 20)
        .await
        .map_err(|e| format!("unreadable response from the repository: {e}"))?;
    if cut {
        return Err("response from the repository is too large".to_owned());
    }
    serde_json::from_slice::<Release>(&body)
        .map(Some)
        .map_err(|e| format!("unreadable response from the repository: {e}"))
}

/// Checks the configured repository and records the result for the API.
pub(super) async fn check(shared: &Shared) -> UpdateStatus {
    // One check at a time (startup, timer, button).
    let _guard = shared.update_lock.lock().await;
    let config = shared
        .updates
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let checked_at_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok());
    let mut status = UpdateStatus {
        current: current(),
        repository: config.watched().map(str::to_owned),
        install: install_kind().to_owned(),
        ..UpdateStatus::default()
    };
    if let Some(repository) = config.watched() {
        status.checked_at_ms = checked_at_ms;
        match latest(&config, repository).await {
            Ok(Some(r)) => {
                status.available = is_newer_version(&r.tag_name, &status.current);
                if status.available {
                    info!(current = %status.current, latest = %r.tag_name, "new version published");
                } else {
                    debug!(latest = %r.tag_name, "no newer version");
                }
                status.latest = Some(r.tag_name);
                status.name = r.name.filter(|n| !n.trim().is_empty());
                status.notes = r.body.filter(|b| !b.trim().is_empty()).map(|mut b| {
                    if b.len() > MAX_NOTES {
                        let mut end = MAX_NOTES;
                        while !b.is_char_boundary(end) {
                            end -= 1;
                        }
                        b.truncate(end);
                        b.push_str("\n…");
                    }
                    b
                });
                status.url = r.html_url;
                status.published_at = r.published_at;
            }
            Ok(None) => debug!("no release published on the watched repository"),
            Err(e) => {
                warn!(error = %e, "cannot check for new versions");
                status.error = Some(e);
            }
        }
    }
    if let Some(api) = shared.api.get() {
        api.set_update_status(status.clone());
    }
    status
}

/// Checks shortly after startup, then every 12 hours.
pub(super) async fn run_checks(shared: Arc<Shared>, cancel: CancellationToken) {
    let mut wait = FIRST_CHECK;
    loop {
        tokio::select! {
            _ = cancel.cancelled() => return,
            _ = tokio::time::sleep(wait) => {}
        }
        wait = CHECK_INTERVAL;
        check(&shared).await;
    }
}

/// Turns the check on or off (the repository stays as configured) and
/// checks.
pub(super) async fn set(shared: &Arc<Shared>, on: bool) -> Result<UpdateStatus, ControlError> {
    let path = shared.managed_updates_file.clone().ok_or_else(|| {
        ControlError::Internal("no configuration file to store settings next to".into())
    })?;
    let next = {
        let mut config = shared.updates.lock().unwrap_or_else(|e| e.into_inner());
        config.check = on;
        config.clone()
    };
    save(&path, &next)
        .map_err(|e| ControlError::Internal(format!("cannot write {}: {e}", path.display())))?;
    info!(
        repository = next.watched().unwrap_or("-"),
        "update check settings changed"
    );
    Ok(check(shared).await)
}

const HEADER: &str = "# Vérification des nouvelles versions, réglée dans l'interface web de RustNVR\n\
# (fichier géré automatiquement). Elle remplace la section [updates] de config.toml.\n\n";

#[derive(Serialize)]
struct StoredFile<'a> {
    updates: &'a UpdatesConfig,
}

/// Writes `settings` to `path`, atomically.
fn save(path: &Path, settings: &UpdatesConfig) -> io::Result<()> {
    let body = toml::to_string(&StoredFile { updates: settings }).map_err(io::Error::other)?;
    let tmp = path.with_file_name(format!("{MANAGED_UPDATES_FILE}.tmp"));
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut f = opts.open(&tmp)?;
    f.write_all(HEADER.as_bytes())?;
    f.write_all(body.as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustnvr_core::config::Config;

    #[test]
    fn saved_settings_load_back() {
        let dir = tempfile::tempdir().expect("tmp");
        let config_path = dir.path().join("config.toml");
        std::fs::write(&config_path, "").expect("config");
        let settings = UpdatesConfig {
            check: true,
            repository: Some("https://gitea.example.org/me/RustNVR".into()),
            token_env: None,
        };
        save(&dir.path().join(MANAGED_UPDATES_FILE), &settings).expect("save");
        let loaded = Config::load_with_env(&config_path, |_| None).expect("load");
        assert_eq!(loaded.updates, settings);
        // No repository: the official one.
        save(
            &dir.path().join(MANAGED_UPDATES_FILE),
            &UpdatesConfig::default(),
        )
        .expect("save");
        let loaded = Config::load_with_env(&config_path, |_| None).expect("load");
        assert_eq!(loaded.updates, UpdatesConfig::default());
        assert_eq!(
            loaded.updates.watched(),
            Some(rustnvr_core::config::OFFICIAL_REPOSITORY)
        );
        // Turned off in the interface: nothing checked.
        let off = UpdatesConfig {
            check: false,
            ..UpdatesConfig::default()
        };
        save(&dir.path().join(MANAGED_UPDATES_FILE), &off).expect("save");
        let loaded = Config::load_with_env(&config_path, |_| None).expect("load");
        assert_eq!(loaded.updates.watched(), None);
        // A file of an earlier version (no `check`): checked.
        std::fs::write(
            dir.path().join(MANAGED_UPDATES_FILE),
            "[updates]
repository = \"https://gitea.example.org/me/RustNVR\"
",
        )
        .expect("write");
        let loaded = Config::load_with_env(&config_path, |_| None).expect("load");
        assert_eq!(
            loaded.updates.watched(),
            Some("https://gitea.example.org/me/RustNVR")
        );
    }

    #[test]
    fn reads_a_gitea_release() {
        let json = r#"{"id":1,"tag_name":"v2026.12.01","name":"RustNVR 2026.12.01","body":"- export\n- IA",
            "html_url":"https://gitea.example.org/me/RustNVR/releases/tag/v2026.12.01",
            "published_at":"2026-11-03T17:00:00Z","draft":false,"prerelease":false}"#;
        let r: Release = serde_json::from_str(json).expect("release");
        assert_eq!(r.tag_name, "v2026.12.01");
        assert!(is_newer_version(&r.tag_name, "2026.11.1"));
        assert_eq!(r.body.as_deref(), Some("- export\n- IA"));
    }

    #[test]
    fn verifies_ed25519_update_signature_and_rejects_tampering() {
        use ring::signature::KeyPair as _;

        // Pinned key must decode cleanly to 32 bytes.
        assert_eq!(pinned_update_public_key().expect("pinned key").len(), 32);

        let rng = ring::rand::SystemRandom::new();
        let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).expect("pkcs8");
        let kp = ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("kp");
        let pub_key: [u8; 32] = kp.public_key().as_ref().try_into().expect("32-byte pubkey");

        let tag = "v2026.12.01-windows.6";
        let file = "rustnvr-2026.12.01-windows.6-windows-x86_64-setup.exe";
        let sha = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let payload = signature_payload(tag, file, sha);
        let sig = kp.sign(payload.as_bytes());
        let sig_b64 = base64::engine::general_purpose::STANDARD.encode(sig.as_ref());

        // Valid signature passes.
        verify_update_signature(&pub_key, tag, file, sha, &format!("{sig_b64}\n")).expect("valid");
        // Tampered SHA-256 fails.
        assert!(
            verify_update_signature(
                &pub_key,
                tag,
                file,
                "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff",
                &sig_b64
            )
            .is_err()
        );
        // Wrong tag (downgrade/replay) fails.
        assert!(
            verify_update_signature(&pub_key, "v2026.12.01-windows.5", file, sha, &sig_b64)
                .is_err()
        );
        // Wrong filename fails.
        assert!(verify_update_signature(&pub_key, tag, "other.exe", sha, &sig_b64).is_err());
        // Wrong public key (e.g. pinned key vs ephemeral key) fails.
        let other = pinned_update_public_key().expect("pinned");
        assert!(verify_update_signature(&other, tag, file, sha, &sig_b64).is_err());
        // Empty or malformed signature fails.
        assert!(verify_update_signature(&pub_key, tag, file, sha, "").is_err());
        assert!(verify_update_signature(&pub_key, tag, file, sha, "not-base64!!!").is_err());
    }
}
