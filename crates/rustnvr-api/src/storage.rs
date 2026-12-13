//! Disk and recordings usage, per destination.

use crate::dto::{
    BrowseEntryDto, BrowseStorageDto, CameraStorageDto, DayStorageDto, DestinationDto, DiskDto,
    StorageDto,
};
use crate::recordings::{parse_segment_name, valid_day};
use crate::state::{ApiState, CameraSource, DestinationInfo, unix_ms};
use rustnvr_core::config::{RemoteConfig, RetentionConfig};
use rustnvr_storage::SegmentTotal;
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

const DAY_MS: f64 = 24.0 * 3600.0 * 1000.0;

#[cfg(unix)]
/// Size, usage and free space of the filesystem holding `path`. Blocking.
pub fn disk_usage(path: &Path) -> Option<DiskDto> {
    let s = rustix::fs::statvfs(path).ok()?;
    let block = s.f_frsize;
    let total = s.f_blocks.saturating_mul(block);
    let free = s.f_bavail.saturating_mul(block);
    Some(DiskDto {
        total_bytes: total,
        used_bytes: total.saturating_sub(s.f_bfree.saturating_mul(block)),
        free_bytes: free,
    })
}

#[cfg(windows)]
/// Size, usage and free space of the filesystem holding `path`. Blocking.
pub fn disk_usage(path: &Path) -> Option<DiskDto> {
    let s = fs4::statvfs(path).ok()?;
    let total = s.total_space();
    Some(DiskDto {
        total_bytes: total,
        used_bytes: total.saturating_sub(s.free_space()),
        free_bytes: s.available_space(),
    })
}

#[cfg(not(any(unix, windows)))]
/// Not available on this platform.
pub fn disk_usage(_: &Path) -> Option<DiskDto> {
    None
}

/// Whether a filesystem is short of space: usage above `percent`, or free
/// space below `min_free_gb`.
pub fn is_low_space(disk: &DiskDto, percent: u8, min_free_gb: Option<u32>) -> bool {
    let used = disk.used_bytes as f64 * 100.0 / disk.total_bytes.max(1) as f64;
    used >= f64::from(percent)
        || min_free_gb.is_some_and(|g| disk.free_bytes < u64::from(g) * 1_000_000_000)
}

/// What was found walking the recordings of a destination.
#[derive(Default)]
struct Walked {
    bytes: u64,
    /// Start of the oldest and of the newest segment.
    oldest_ms: Option<i64>,
    newest_ms: Option<i64>,
}

impl Walked {
    fn add(&mut self, start_ms: i64, bytes: u64) {
        self.bytes += bytes;
        self.oldest_ms = Some(self.oldest_ms.map_or(start_ms, |o| o.min(start_ms)));
        self.newest_ms = Some(self.newest_ms.map_or(start_ms, |n| n.max(start_ms)));
    }

    /// Average bytes written per day, over at least one hour of recordings.
    fn rate_per_day(&self) -> Option<f64> {
        match (self.oldest_ms, self.newest_ms) {
            (Some(o), Some(n)) if n - o >= 3_600_000 && self.bytes > 0 => {
                Some(self.bytes as f64 / ((n - o) as f64 / DAY_MS))
            }
            _ => None,
        }
    }
}

/// Days until `disk` is full at `rate` bytes per day.
fn days_until_full(disk: Option<&DiskDto>, rate: Option<f64>) -> Option<f64> {
    match (disk, rate) {
        (Some(d), Some(rate)) if rate > 0.0 => Some(d.free_bytes as f64 / rate),
        _ => None,
    }
}

/// How a destination's disk fills up: `(days until full, steady)`.
/// Steady when its retention frees the space as fast as it is written at
/// `rate`: a free space kept, or recordings capped (age or size) below
/// what they and the free space can hold; there is then no day it gets full.
fn fill_estimate(
    disk: Option<&DiskDto>,
    recordings_bytes: u64,
    rate: Option<f64>,
    retention: &RetentionConfig,
) -> (Option<f64>, bool) {
    let (Some(d), Some(rate)) = (disk, rate) else {
        return (None, false);
    };
    if rate <= 0.0 {
        return (None, false);
    }
    let room = recordings_bytes as f64 + d.free_bytes as f64;
    let capped = [
        retention.retention_days.map(|days| rate * f64::from(days)),
        retention.max_size_gb.map(|gb| f64::from(gb) * 1e9),
    ]
    .into_iter()
    .flatten()
    .any(|kept| kept <= room);
    if retention.min_free_gb.is_some() || capped {
        (None, true)
    } else {
        (days_until_full(disk, Some(rate)), false)
    }
}

/// State of a destination. Blocking (filesystem calls): call from a blocking thread.
/// `walked`: its recordings, when they were walked (`GET /storage`).
fn destination_dto(
    d: &DestinationInfo,
    cameras: &[CameraSource],
    walked: Option<&Walked>,
    low_space_percent: u8,
) -> DestinationDto {
    let reason = d.destination().unavailable_reason();
    let disk = if reason.is_none() {
        disk_usage(&d.root)
    } else {
        None
    };
    let used_by: Vec<String> = cameras
        .iter()
        .filter(|c| c.record_destinations.contains(&d.id))
        .map(|c| c.id.to_string())
        .collect();
    // A remote destination's disk is only its local outbox, and a disk no
    // camera records to does not fill up.
    let (estimated_days_until_full, steady) = match walked {
        Some(w) if d.remote.is_none() && !used_by.is_empty() => {
            fill_estimate(disk.as_ref(), w.bytes, w.rate_per_day(), &d.retention)
        }
        _ => (None, false),
    };
    DestinationDto {
        id: d.id.clone(),
        name: d.name.clone(),
        kind: match (&d.remote, d.is_local()) {
            (Some(r), _) => r.kind(),
            (None, true) => "local",
            (None, false) => "nas",
        },
        path: d.root.display().to_string(),
        managed: d.managed || d.is_local(),
        require_mount: d.require_mount,
        available: reason.is_none(),
        disk: disk.clone(),
        unavailable_reason: reason,
        retention_days: d.retention.retention_days,
        max_size_gb: d.retention.max_size_gb,
        min_free_gb: d.retention.min_free_gb,
        low_space: disk
            .as_ref()
            .is_some_and(|k| is_low_space(k, low_space_percent, d.retention.min_free_gb)),
        remote: d.remote.as_ref().map(remote_json),
        upload: d.upload.as_ref().map(|u| {
            let s = u.borrow();
            serde_json::json!({
                "pending": s.pending,
                "uploaded": s.uploaded,
                "uploaded_bytes": s.uploaded_bytes,
                "last_upload_ms": s.last_upload_ms,
                "error": s.error,
                "host_key": s.host_key,
            })
        }),
        used_by,
        recordings_bytes: walked.map(|w| w.bytes),
        estimated_days_until_full,
        steady,
    }
}

/// Every destination with its state, without walking recordings.
pub(crate) fn destinations(state: &ApiState) -> Vec<DestinationDto> {
    let cameras = state.cameras();
    state
        .destinations()
        .iter()
        .map(|d| destination_dto(d, &cameras, None, state.low_space_percent()))
        .collect()
}

/// Storage figures of every available destination, from the segment index
/// (`totals`, summed per destination, camera and day) when there is one,
/// otherwise by walking the recordings. Blocking (disk usage, the walk).
pub(crate) fn compute(state: &ApiState, totals: Option<&[SegmentTotal]>) -> StorageDto {
    let cams = state.cameras();
    let dests = state.destinations();
    let mut days: BTreeMap<String, u64> = BTreeMap::new();
    let mut cameras: Vec<CameraStorageDto> = cams
        .iter()
        .map(|c| CameraStorageDto {
            camera: c.id.to_string(),
            bytes: 0,
            segments: 0,
            oldest_ms: None,
            newest_ms: None,
        })
        .collect();
    let mut destination_dtos = Vec::new();
    let mut local_rate = None;
    let mut local_estimate = (None, false);
    for d in &dests {
        let mut walked = Walked::default();
        if let (true, Some(totals)) = (d.destination().is_available(), totals) {
            for t in totals.iter().filter(|t| t.destination == d.id) {
                let Some(c) = cameras.iter_mut().find(|c| c.camera == t.camera) else {
                    continue;
                };
                c.bytes += t.bytes;
                c.segments += t.segments;
                c.oldest_ms = Some(c.oldest_ms.map_or(t.oldest_ms, |o| o.min(t.oldest_ms)));
                c.newest_ms = Some(c.newest_ms.map_or(t.newest_ms, |n| n.max(t.newest_ms)));
                *days.entry(t.day.clone()).or_default() += t.bytes;
                walked.add(t.oldest_ms, 0);
                walked.add(t.newest_ms, t.bytes);
            }
        } else if d.destination().is_available() {
            for c in cameras.iter_mut() {
                let Ok(day_dirs) = std::fs::read_dir(d.root.join(&c.camera)) else {
                    continue;
                };
                for day in day_dirs.flatten() {
                    let day_name = day.file_name().to_string_lossy().into_owned();
                    if !valid_day(&day_name) {
                        continue;
                    }
                    let Ok(files) = std::fs::read_dir(day.path()) else {
                        continue;
                    };
                    for f in files.flatten() {
                        let name = f.file_name();
                        let Some(start) = name.to_str().and_then(parse_segment_name) else {
                            continue;
                        };
                        let Ok(meta) = f.metadata() else { continue };
                        c.bytes += meta.len();
                        c.segments += 1;
                        c.oldest_ms = Some(c.oldest_ms.map_or(start, |o: i64| o.min(start)));
                        c.newest_ms = Some(c.newest_ms.map_or(start, |n: i64| n.max(start)));
                        *days.entry(day_name.clone()).or_default() += meta.len();
                        walked.add(start, meta.len());
                    }
                }
            }
        }
        if d.is_local() {
            local_rate = walked.rate_per_day();
        }
        let dto = destination_dto(d, &cams, Some(&walked), state.low_space_percent());
        if d.is_local() {
            local_estimate = (dto.estimated_days_until_full, dto.steady);
        }
        destination_dtos.push(dto);
    }
    let recordings_bytes: u64 = cameras.iter().map(|c| c.bytes).sum();
    let disk = disk_usage(&state.recordings_dir);

    // Fill rate of the local disk, from its own recordings.
    let fill_rate = local_rate;
    // Estimated like the local destination (retention, cameras recording to it).
    let (estimated_days_until_full, steady) = local_estimate;
    let retention_configured = dests
        .iter()
        .any(|d| d.retention.retention_days.is_some() || d.retention.max_size_gb.is_some());
    StorageDto {
        recordings_dir: state.recordings_dir.display().to_string(),
        destinations: destination_dtos,
        default_destination: state.default_destination(),
        disk,
        recordings_bytes,
        cameras,
        days: days
            .into_iter()
            .map(|(day, bytes)| DayStorageDto { day, bytes })
            .collect(),
        fill_rate_bytes_per_day: fill_rate,
        estimated_days_until_full,
        steady,
        retention_configured,
        computed_at_ms: unix_ms(SystemTime::now()),
    }
}

/// Public settings of a remote destination: never a secret, only whether
/// one is set.
fn remote_json(r: &RemoteConfig) -> serde_json::Value {
    match r {
        RemoteConfig::S3(s) => serde_json::json!({
            "type": "s3",
            "endpoint": s.endpoint,
            "region": s.region,
            "bucket": s.bucket,
            "prefix": s.prefix,
            "access_key_id": s.access_key_id,
            "has_secret": s.secret_access_key.is_some() || s.secret_access_key_env.is_some(),
        }),
        RemoteConfig::Sftp(s) => serde_json::json!({
            "type": "sftp",
            "host": s.host,
            "port": s.port,
            "username": s.username,
            "remote_dir": s.remote_dir,
            "host_key": s.host_key,
            "private_key": s.private_key.as_ref().map(|p| p.display().to_string()),
            "has_password": s.password.is_some() || s.password_env.is_some(),
        }),
    }
}

/// Errors returned while browsing or creating storage directories.
#[derive(Debug)]
pub(crate) enum BrowseError {
    Invalid(String),
    NotFound(String),
    Forbidden(String),
    Conflict(String),
}

const BROWSE_PLATFORM: &str = if cfg!(windows) { "windows" } else { "unix" };

/// Validates and normalizes an absolute directory path without `..` traversal.
fn validate_browse_path(raw: &str) -> Result<PathBuf, BrowseError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(BrowseError::Invalid("path is required".into()));
    }
    if trimmed.contains('\0') {
        return Err(BrowseError::Invalid("path contains a null byte".into()));
    }
    let p = Path::new(trimmed);
    if !p.is_absolute() {
        return Err(BrowseError::Invalid("path must be absolute".into()));
    }
    let mut clean = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::ParentDir => {
                return Err(BrowseError::Invalid(
                    "path traversal ('..') is not allowed".into(),
                ));
            }
            Component::CurDir => {}
            #[cfg(windows)]
            Component::Prefix(prefix) => {
                use std::path::Prefix;
                match prefix.kind() {
                    Prefix::Disk(_) | Prefix::UNC(_, _) => clean.push(prefix.as_os_str()),
                    _ => {
                        return Err(BrowseError::Invalid(
                            "unsupported Windows path prefix".into(),
                        ));
                    }
                }
            }
            other => clean.push(other.as_os_str()),
        }
    }
    match std::fs::metadata(&clean) {
        Ok(meta) if meta.is_dir() => Ok(clean),
        Ok(_) => Err(BrowseError::Invalid(format!(
            "not a directory: {}",
            clean.display()
        ))),
        Err(e) if e.kind() == ErrorKind::NotFound => Err(BrowseError::NotFound(format!(
            "directory not found: {}",
            clean.display()
        ))),
        Err(e) if e.kind() == ErrorKind::PermissionDenied => Err(BrowseError::Forbidden(format!(
            "permission denied: {}",
            clean.display()
        ))),
        Err(e) => Err(BrowseError::Invalid(format!(
            "cannot access {}: {e}",
            clean.display()
        ))),
    }
}

/// Lists available Windows drive roots (`A:\`..`Z:\`) with disk space when known.
#[cfg(windows)]
fn list_roots() -> BrowseStorageDto {
    let mut entries = Vec::new();
    for letter in b'A'..=b'Z' {
        let root = format!("{}:\\", letter as char);
        let p = Path::new(&root);
        if std::fs::metadata(p).is_ok_and(|m| m.is_dir()) {
            let disk = disk_usage(p);
            entries.push(BrowseEntryDto {
                name: root.clone(),
                path: root,
                kind: "drive",
                disk,
            });
        }
    }
    BrowseStorageDto {
        path: None,
        parent: None,
        can_go_up: false,
        platform: BROWSE_PLATFORM,
        entries,
    }
}

/// Lists subdirectories of `dir`. Blocking.
fn list_directory(dir: &Path) -> Result<BrowseStorageDto, BrowseError> {
    let read = std::fs::read_dir(dir).map_err(|e| match e.kind() {
        ErrorKind::NotFound => {
            BrowseError::NotFound(format!("directory not found: {}", dir.display()))
        }
        ErrorKind::PermissionDenied => {
            BrowseError::Forbidden(format!("permission denied: {}", dir.display()))
        }
        _ => BrowseError::Invalid(format!("cannot read {}: {e}", dir.display())),
    })?;
    let mut entries = Vec::new();
    for entry in read.flatten() {
        let is_dir = entry.file_type().is_ok_and(|ft| ft.is_dir())
            || std::fs::metadata(entry.path()).is_ok_and(|m| m.is_dir());
        if !is_dir {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        entries.push(BrowseEntryDto {
            name,
            path: entry.path().display().to_string(),
            kind: "directory",
            disk: None,
        });
    }
    entries.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    let parent = dir.parent().map(|p| p.display().to_string());
    // On Windows, a drive root like `C:\` has `parent() == None`, and going
    // up returns to the drive list (`path: None`).
    let can_go_up = parent.is_some() || cfg!(windows);
    Ok(BrowseStorageDto {
        path: Some(dir.display().to_string()),
        parent,
        can_go_up,
        platform: BROWSE_PLATFORM,
        entries,
    })
}

/// Browses drives/roots (when `path` is empty/omitted) or subdirectories of
/// `path`. Blocking (filesystem calls): call from a blocking thread.
pub(crate) fn browse(path: Option<&str>) -> Result<BrowseStorageDto, BrowseError> {
    let trimmed = path.map(str::trim).filter(|s| !s.is_empty());
    match trimmed {
        None => {
            #[cfg(windows)]
            {
                Ok(list_roots())
            }
            #[cfg(not(windows))]
            {
                list_directory(Path::new("/"))
            }
        }
        Some(raw) => {
            let dir = validate_browse_path(raw)?;
            list_directory(&dir)
        }
    }
}

/// Creates a single child directory `name` inside an existing absolute `parent`
/// directory. Blocking: call from a blocking thread.
pub(crate) fn create_directory(parent: &str, name: &str) -> Result<BrowseEntryDto, BrowseError> {
    let parent_dir = validate_browse_path(parent)?;
    let name = name.trim();
    if name.is_empty() || name.len() > 255 {
        return Err(BrowseError::Invalid(
            "folder name must be between 1 and 255 characters".into(),
        ));
    }
    if name == "."
        || name == ".."
        || name.contains(['/', '\\', '\0'])
        || (cfg!(windows) && name.contains([':', '<', '>', '"', '|', '?', '*']))
    {
        return Err(BrowseError::Invalid("invalid folder name".into()));
    }
    let mut comps = Path::new(name).components();
    if !matches!(comps.next(), Some(Component::Normal(_))) || comps.next().is_some() {
        return Err(BrowseError::Invalid(
            "folder name must be a single directory name".into(),
        ));
    }
    let target = parent_dir.join(name);
    std::fs::create_dir(&target).map_err(|e| match e.kind() {
        ErrorKind::AlreadyExists => {
            BrowseError::Conflict(format!("directory already exists: {}", target.display()))
        }
        ErrorKind::PermissionDenied => {
            BrowseError::Forbidden(format!("permission denied: {}", target.display()))
        }
        _ => BrowseError::Invalid(format!("cannot create {}: {e}", target.display())),
    })?;
    Ok(BrowseEntryDto {
        name: name.to_owned(),
        path: target.display().to_string(),
        kind: "directory",
        disk: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimates_days_until_full_from_its_own_recordings() {
        let mut w = Walked::default();
        w.add(0, 500);
        // Less than one hour of recordings: no estimate.
        w.add(1_800_000, 500);
        assert_eq!(w.rate_per_day(), None);
        // 2 GB written over half a day: 4 GB per day.
        let mut w = Walked::default();
        w.add(0, 1_000_000_000);
        w.add(43_200_000, 1_000_000_000);
        assert_eq!(w.rate_per_day(), Some(4e9));
        let disk = DiskDto {
            total_bytes: 100_000_000_000,
            used_bytes: 60_000_000_000,
            free_bytes: 40_000_000_000,
        };
        assert_eq!(days_until_full(Some(&disk), w.rate_per_day()), Some(10.0));
        assert_eq!(days_until_full(None, w.rate_per_day()), None);
        assert_eq!(days_until_full(Some(&disk), None), None);
    }

    #[test]
    fn a_disk_kept_by_its_retention_never_gets_full() {
        // 63 GB a day, 1264 GB kept, 591 GB free (a NAS kept 20 days).
        let disk = DiskDto {
            total_bytes: 2_000_000_000_000,
            used_bytes: 1_409_000_000_000,
            free_bytes: 591_000_000_000,
        };
        let kept = 1_264_000_000_000;
        let rate = Some(63e9);
        let none = RetentionConfig::default();
        let (days, steady) = fill_estimate(Some(&disk), kept, rate, &none);
        assert!(!steady);
        assert!((days.expect("days") - 591.0 / 63.0).abs() < 1e-9);
        let twenty_days = RetentionConfig {
            retention_days: Some(20),
            ..RetentionConfig::default()
        };
        assert_eq!(
            fill_estimate(Some(&disk), kept, rate, &twenty_days),
            (None, true)
        );
        // 40 days need 2520 GB: more than the 1855 GB it can hold.
        let forty_days = RetentionConfig {
            retention_days: Some(40),
            ..RetentionConfig::default()
        };
        assert!(!fill_estimate(Some(&disk), kept, rate, &forty_days).1);
        let capped = RetentionConfig {
            max_size_gb: Some(1500),
            ..RetentionConfig::default()
        };
        assert_eq!(
            fill_estimate(Some(&disk), kept, rate, &capped),
            (None, true)
        );
        let free_kept = RetentionConfig {
            min_free_gb: Some(50),
            ..RetentionConfig::default()
        };
        assert_eq!(
            fill_estimate(Some(&disk), kept, rate, &free_kept),
            (None, true)
        );
        assert_eq!(fill_estimate(None, kept, rate, &twenty_days), (None, false));
        assert_eq!(
            fill_estimate(Some(&disk), kept, None, &twenty_days),
            (None, false)
        );
    }

    #[test]
    #[cfg(any(unix, windows))]
    fn reads_disk_usage() {
        let dir = tempfile::tempdir().expect("tmp");
        let d = disk_usage(dir.path()).expect("disk usage");
        assert!(d.total_bytes > 0);
        assert!(d.used_bytes <= d.total_bytes);
        assert!(d.free_bytes <= d.total_bytes);
    }

    #[test]
    fn browse_lists_only_subdirectories_sorted_and_rejects_traversal() {
        let dir = tempfile::tempdir().expect("tmp");
        std::fs::create_dir(dir.path().join("beta")).expect("beta");
        std::fs::create_dir(dir.path().join("Alpha")).expect("Alpha");
        std::fs::write(dir.path().join("file.txt"), b"x").expect("file");

        let root_str = dir.path().display().to_string();
        let listing = browse(Some(&root_str)).expect("browse temp dir");
        assert_eq!(listing.path.as_deref(), Some(root_str.as_str()));
        assert!(listing.can_go_up);
        let names: Vec<&str> = listing.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["Alpha", "beta"]);
        assert!(listing.entries.iter().all(|e| e.kind == "directory"));

        // Relative path rejected.
        assert!(matches!(
            browse(Some("relative/path")),
            Err(BrowseError::Invalid(_))
        ));
        // Path traversal rejected.
        let traversal = dir.path().join("Alpha").join("..").display().to_string();
        assert!(matches!(
            browse(Some(&traversal)),
            Err(BrowseError::Invalid(_))
        ));
        // File path rejected.
        let file_path = dir.path().join("file.txt").display().to_string();
        assert!(matches!(
            browse(Some(&file_path)),
            Err(BrowseError::Invalid(_))
        ));
        // Non-existent path -> NotFound.
        let missing = dir.path().join("does-not-exist").display().to_string();
        assert!(matches!(
            browse(Some(&missing)),
            Err(BrowseError::NotFound(_))
        ));
    }

    #[test]
    #[cfg(windows)]
    fn browse_windows_roots_and_drive_up_navigation() {
        let roots = browse(None).expect("windows roots");
        assert_eq!(roots.platform, "windows");
        assert_eq!(roots.path, None);
        assert_eq!(roots.parent, None);
        assert!(!roots.can_go_up);
        assert!(!roots.entries.is_empty());
        let first = &roots.entries[0];
        assert_eq!(first.kind, "drive");
        assert!(first.path.ends_with(":\\"));
        assert!(first.disk.as_ref().is_some_and(|d| d.total_bytes > 0));

        // Browsing a drive root allows going back up to the drive list.
        let drive = browse(Some(&first.path)).expect("browse drive root");
        assert_eq!(drive.path.as_deref(), Some(first.path.as_str()));
        assert_eq!(drive.parent, None);
        assert!(drive.can_go_up);
    }

    #[test]
    fn create_directory_validates_and_creates_subfolder() {
        let dir = tempfile::tempdir().expect("tmp");
        let parent = dir.path().display().to_string();
        let created = create_directory(&parent, "Recordings").expect("create dir");
        assert_eq!(created.name, "Recordings");
        assert_eq!(created.kind, "directory");
        assert!(dir.path().join("Recordings").is_dir());

        // Duplicate returns Conflict.
        assert!(matches!(
            create_directory(&parent, "Recordings"),
            Err(BrowseError::Conflict(_))
        ));
        // Invalid names rejected.
        for bad in ["", "   ", ".", "..", "a/b", "a\\b"] {
            assert!(
                matches!(create_directory(&parent, bad), Err(BrowseError::Invalid(_))),
                "expected Invalid for {bad:?}"
            );
        }
    }
}
