//! The OpenVINO build of ONNX Runtime, so that the built-in recognition runs
//! on the graphics chip of an Intel processor (YOLOX-m on the HD 530 of an
//! i5-6500: 180 ms instead of 446 ms on its cores; docs/MESURES.md).
//!
//! It is not shipped with RustNVR (≈ 160 MB): Paramètres → Intelligence
//! artificielle downloads the official package of Intel and Microsoft from
//! PyPI (a fixed version and SHA-256, like the models), then keeps only the
//! libraries it needs in `<data>/openvino/`. That build of ONNX Runtime is
//! older than the one of the archives (1.24 against 1.32), which `ort`
//! accepts (from 1.17 on); it replaces it for the whole process, so a change
//! takes effect at the next start. The graphics chip also needs Intel's
//! OpenCL driver: the machine's, or the one `crate::intel_driver`
//! downloads.

use crate::models::ModelInfo;
use std::io::Read as _;
use std::path::{Path, PathBuf};

/// The package: ONNX Runtime 1.24.1 with OpenVINO 2025.4.1, for Linux x86-64
/// (glibc 2.28 and later), from PyPI.
#[cfg(not(windows))]
pub const RUNTIME: ModelInfo = ModelInfo {
    id: "openvino",
    name: "Puce Intel : OpenVINO 2025.4 (ONNX Runtime 1.24)",
    file: "onnxruntime_openvino-1.24.1-cp312-cp312-manylinux_2_28_x86_64.whl",
    url: "https://files.pythonhosted.org/packages/50/cf/17ba72de2df0fcba349937d2788f154397bbc2d1a2d67772a97e26f6bc5f/onnxruntime_openvino-1.24.1-cp312-cp312-manylinux_2_28_x86_64.whl",
    sha256: "d617fac2f59a6ab5ea59a788c3e1592240a129642519aaeaa774761dfe35150e",
    bytes: 84_433_207,
    license: "MIT (ONNX Runtime), Apache-2.0 (OpenVINO)",
    hint: "Fait calculer la reconnaissance par la puce graphique d'un processeur Intel (mini-PC, NUC…) : YOLOX-m en ≈ 180 ms au lieu de ≈ 450 ms sur une puce HD 530. Paquet de 84 Mo, ≈ 150 Mo une fois installé. Pris en compte au prochain démarrage.",
};

/// The package: ONNX Runtime 1.24.1 with the OpenVINO execution provider for
/// Windows x86-64, from PyPI (paired with [`OPENVINO_LIBS`]).
#[cfg(windows)]
pub const RUNTIME: ModelInfo = ModelInfo {
    id: "openvino",
    name: "Puce Intel : OpenVINO 2025.4 (ONNX Runtime 1.24)",
    file: "onnxruntime_openvino-1.24.1-cp312-cp312-win_amd64.whl",
    url: "https://files.pythonhosted.org/packages/59/37/d301f2c68b19a9485ed5db3047e0fb52478f3e73eb08c7d2a7c61be7cc1c/onnxruntime_openvino-1.24.1-cp312-cp312-win_amd64.whl",
    sha256: "f186335a9c9b255633275290da7521d3d4d14c7773fee3127bfa040234d3fa5a",
    bytes: 13_658_075,
    license: "MIT (ONNX Runtime), Apache-2.0 (OpenVINO)",
    hint: "Fait calculer la reconnaissance par la puce graphique d'un processeur Intel (mini-PC, NUC, PC Windows…) avec le pilote Intel déjà installé. Paquets de 55 Mo, ≈ 150 Mo une fois installés. Pris en compte au prochain démarrage.",
};

/// OpenVINO 2025.4.1 runtime DLLs for Windows x86-64, from PyPI (on Windows,
/// `onnxruntime-openvino` loads `openvino.dll` separately instead of bundling it).
#[cfg(windows)]
pub const OPENVINO_LIBS: ModelInfo = ModelInfo {
    id: "openvino-libs",
    name: "OpenVINO 2025.4.1 runtime (Windows)",
    file: "openvino-2025.4.1-20426-cp312-cp312-win_amd64.whl",
    url: "https://files.pythonhosted.org/packages/64/c2/582bd6d01fc6588bfe35c0f363d294a54daa4587cafe30e932fa51420d04/openvino-2025.4.1-20426-cp312-cp312-win_amd64.whl",
    sha256: "c50293d1463698012eaa526dcc83f841b85a3f4952eea4c9445c83e0346f8e80",
    bytes: 41_791_284,
    license: "Apache-2.0 (OpenVINO)",
    hint: "",
};

/// Total bytes downloaded to install OpenVINO on this platform.
#[cfg(not(windows))]
pub const DOWNLOAD_BYTES: u64 = RUNTIME.bytes;

/// Total bytes downloaded to install OpenVINO on this platform.
#[cfg(windows)]
pub const DOWNLOAD_BYTES: u64 = RUNTIME.bytes + OPENVINO_LIBS.bytes;

/// Folder of the package inside the wheel.
const PREFIX: &str = "onnxruntime/capi/";

/// Files kept, with the name they get; then the other names they are
/// looked for under (symbolic links).
#[cfg(not(windows))]
const FILES: &[(&str, &str, &[&str])] = &[
    // Loaded by path: one plain name is enough.
    ("libonnxruntime.so.1.24.1", "libonnxruntime.so", &[]),
    (
        "libonnxruntime_providers_openvino.so",
        "libonnxruntime_providers_openvino.so",
        &[],
    ),
    (
        "libonnxruntime_providers_shared.so",
        "libonnxruntime_providers_shared.so",
        &[],
    ),
    (
        "libopenvino.so.2541",
        "libopenvino.so.2541",
        &["libopenvino.so"],
    ),
    (
        "libopenvino_onnx_frontend.so.2541",
        "libopenvino_onnx_frontend.so.2541",
        &["libopenvino_onnx_frontend.so"],
    ),
    (
        "libopenvino_intel_gpu_plugin.so",
        "libopenvino_intel_gpu_plugin.so",
        &[],
    ),
    (
        "libopenvino_intel_cpu_plugin.so",
        "libopenvino_intel_cpu_plugin.so",
        &[],
    ),
    (
        "libopenvino_intel_npu_plugin.so",
        "libopenvino_intel_npu_plugin.so",
        &[],
    ),
    (
        "libopenvino_auto_plugin.so",
        "libopenvino_auto_plugin.so",
        &[],
    ),
    (
        "libopenvino_hetero_plugin.so",
        "libopenvino_hetero_plugin.so",
        &[],
    ),
    ("libtbb.so.12", "libtbb.so.12", &["libtbb.so"]),
    ("libtbbmalloc.so", "libtbbmalloc.so", &["libtbbmalloc.so.2"]),
];

/// Files kept from `onnxruntime_openvino` on Windows.
#[cfg(windows)]
const ORT_WIN_FILES: &[&str] = &[
    "onnxruntime.dll",
    "onnxruntime_providers_openvino.dll",
    "onnxruntime_providers_shared.dll",
];

/// Folder of OpenVINO DLLs inside the `openvino` Windows wheel.
#[cfg(windows)]
const OV_WIN_PREFIX: &str = "openvino/libs/";

/// Files kept from `openvino` on Windows.
#[cfg(windows)]
const OV_WIN_FILES: &[&str] = &[
    "openvino.dll",
    "openvino_onnx_frontend.dll",
    "openvino_ir_frontend.dll",
    "openvino_intel_gpu_plugin.dll",
    "openvino_intel_cpu_plugin.dll",
    "openvino_intel_npu_plugin.dll",
    "openvino_auto_plugin.dll",
    "openvino_hetero_plugin.dll",
    "tbb12.dll",
    "tbbmalloc.dll",
    "tbbbind_2_5.dll",
    "cache.json",
];

/// Licence texts kept next to the libraries (path in the wheel, name).
const NOTICES: &[(&str, &str)] = &[
    ("onnxruntime/LICENSE", "LICENSE-onnxruntime"),
    (
        "onnxruntime/ThirdPartyNotices.txt",
        "ThirdPartyNotices-onnxruntime.txt",
    ),
];

/// OpenVINO licence text inside the Windows `openvino` wheel.
#[cfg(windows)]
const OV_WIN_NOTICES: &[(&str, &str)] = &[(
    "openvino-2025.4.1.dist-info/licenses/LICENSE",
    "LICENSE-openvino",
)];

/// Version marker written in `<data>/openvino/version`.
#[cfg(not(windows))]
fn version_marker() -> String {
    RUNTIME.file.to_owned()
}

/// Version marker written in `<data>/openvino/version`.
#[cfg(windows)]
fn version_marker() -> String {
    format!("{}\n{}", RUNTIME.file, OPENVINO_LIBS.file)
}

/// Where the package is installed: `<data>/openvino`.
pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("openvino")
}

/// Whether the installed package is the one this RustNVR downloads
/// ([`RUNTIME`]); `false` also when none is installed. An older one still
/// works: an update is offered.
pub fn current(data_dir: &Path) -> bool {
    std::fs::read_to_string(dir(data_dir).join("version"))
        .is_ok_and(|v| v.trim() == version_marker())
}

/// The ONNX Runtime library of the installed package, when every file is
/// there. Blocking (a few `stat`).
#[cfg(not(windows))]
pub fn installed(data_dir: &Path) -> Option<PathBuf> {
    let dir = dir(data_dir);
    FILES
        .iter()
        .all(|(_, name, _)| dir.join(name).is_file())
        .then(|| dir.join("libonnxruntime.so"))
}

/// The ONNX Runtime library of the installed package, when every file is
/// there. Blocking (a few `stat`).
#[cfg(windows)]
pub fn installed(data_dir: &Path) -> Option<PathBuf> {
    let dir = dir(data_dir);
    ORT_WIN_FILES
        .iter()
        .chain(OV_WIN_FILES.iter())
        .all(|name| dir.join(name).is_file())
        .then(|| dir.join("onnxruntime.dll"))
}

/// Downloads the package (checked by its SHA-256) and installs its
/// libraries in `<data>/openvino`; the downloaded file is removed after.
/// Returns the ONNX Runtime library.
#[cfg(not(windows))]
pub async fn install(data_dir: &Path) -> Result<PathBuf, String> {
    let download_dir = data_dir.join("openvino.download");
    let wheel = crate::models::download(&RUNTIME, &download_dir).await?;
    let target = dir(data_dir);
    let staging = data_dir.join("openvino.new");
    let result = tokio::task::spawn_blocking(move || {
        let _ = std::fs::remove_dir_all(&staging);
        extract(&wheel, &staging)?;
        std::fs::write(staging.join("version"), version_marker())
            .map_err(|e| format!("impossible d'écrire {} : {e}", staging.display()))?;
        // The previous install goes only once the new one is complete.
        let _ = std::fs::remove_dir_all(&target);
        std::fs::rename(&staging, &target)
            .map_err(|e| format!("impossible d'installer {} : {e}", target.display()))?;
        Ok::<_, String>(target.join("libonnxruntime.so"))
    })
    .await
    .map_err(|e| e.to_string())?;
    let _ = tokio::fs::remove_dir_all(&download_dir).await;
    result
}

/// Downloads both Windows wheels (`onnxruntime-openvino` and `openvino`, each
/// checked by its SHA-256) and installs their DLLs in `<data>/openvino`.
/// Returns the ONNX Runtime library (`onnxruntime.dll`).
#[cfg(windows)]
pub async fn install(data_dir: &Path) -> Result<PathBuf, String> {
    let download_dir = data_dir.join("openvino.download");
    let ort_wheel = crate::models::download(&RUNTIME, &download_dir).await?;
    let ov_wheel = crate::models::download(&OPENVINO_LIBS, &download_dir).await?;
    let target = dir(data_dir);
    let staging = data_dir.join("openvino.new");
    let result = tokio::task::spawn_blocking(move || {
        let _ = std::fs::remove_dir_all(&staging);
        extract_windows(&ort_wheel, &ov_wheel, &staging)?;
        std::fs::write(staging.join("version"), version_marker())
            .map_err(|e| format!("impossible d'écrire {} : {e}", staging.display()))?;
        // The previous install goes only once the new one is complete.
        let _ = std::fs::remove_dir_all(&target);
        std::fs::rename(&staging, &target)
            .map_err(|e| format!("impossible d'installer {} : {e}", target.display()))?;
        Ok::<_, String>(target.join("onnxruntime.dll"))
    })
    .await
    .map_err(|e| e.to_string())?;
    let _ = tokio::fs::remove_dir_all(&download_dir).await;
    result
}

/// Extracts `entries` `(path_in_zip, dest_name)` from `wheel` into `dir`.
fn extract_entries(wheel: &Path, dir: &Path, entries: &[(String, &str)]) -> Result<(), String> {
    let file = std::fs::File::open(wheel)
        .map_err(|e| format!("impossible de lire {} : {e}", wheel.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("paquet illisible : {e}"))?;
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("impossible de créer {} : {e}", dir.display()))?;
    for (from, name) in entries {
        let mut entry = zip
            .by_name(from)
            .map_err(|e| format!("{from} absent du paquet : {e}"))?;
        let mut data = Vec::with_capacity(usize::try_from(entry.size()).unwrap_or(0));
        entry
            .read_to_end(&mut data)
            .map_err(|e| format!("{from} illisible : {e}"))?;
        write_file(&dir.join(name), &data)?;
    }
    Ok(())
}

/// Writes the kept files of `wheel` (a zip archive) into `dir`.
#[cfg(not(windows))]
fn extract(wheel: &Path, dir: &Path) -> Result<(), String> {
    let wanted: Vec<(String, &str)> = FILES
        .iter()
        .map(|(from, name, _)| (format!("{PREFIX}{from}"), *name))
        .chain(
            NOTICES
                .iter()
                .map(|(from, name)| ((*from).to_owned(), *name)),
        )
        .collect();
    extract_entries(wheel, dir, &wanted)?;
    for (_, name, aliases) in FILES {
        for alias in *aliases {
            link(name, &dir.join(alias))?;
        }
    }
    Ok(())
}

/// Writes the kept DLLs and notices of both Windows wheels into `dir`.
#[cfg(windows)]
fn extract_windows(ort_wheel: &Path, ov_wheel: &Path, dir: &Path) -> Result<(), String> {
    let ort_entries: Vec<(String, &str)> = ORT_WIN_FILES
        .iter()
        .map(|name| (format!("{PREFIX}{name}"), *name))
        .chain(
            NOTICES
                .iter()
                .map(|(from, name)| ((*from).to_owned(), *name)),
        )
        .collect();
    extract_entries(ort_wheel, dir, &ort_entries)?;

    let ov_entries: Vec<(String, &str)> = OV_WIN_FILES
        .iter()
        .map(|name| (format!("{OV_WIN_PREFIX}{name}"), *name))
        .chain(
            OV_WIN_NOTICES
                .iter()
                .map(|(from, name)| ((*from).to_owned(), *name)),
        )
        .collect();
    extract_entries(ov_wheel, dir, &ov_entries)
}

#[cfg(unix)]
pub(crate) fn write_file(path: &Path, data: &[u8]) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::write(path, data)
        .map_err(|e| format!("impossible d'écrire {} : {e}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644))
        .map_err(|e| format!("{} : {e}", path.display()))
}

#[cfg(not(unix))]
pub(crate) fn write_file(path: &Path, data: &[u8]) -> Result<(), String> {
    std::fs::write(path, data).map_err(|e| format!("impossible d'écrire {} : {e}", path.display()))
}

/// `alias` → `target` (a name in the same folder).
#[cfg(unix)]
fn link(target: &str, alias: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(target, alias)
        .map_err(|e| format!("impossible de créer {} : {e}", alias.display()))
}

#[cfg(all(not(unix), not(windows)))]
fn link(target: &str, alias: &Path) -> Result<(), String> {
    let source = alias.with_file_name(target);
    std::fs::copy(&source, alias)
        .map(|_| ())
        .map_err(|e| format!("impossible de créer {} : {e}", alias.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    /// A wheel with every expected file, each holding its own name.
    #[cfg(not(windows))]
    fn fake_wheel(path: &Path, skip: Option<&str>) {
        let file = std::fs::File::create(path).expect("wheel");
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        let names = FILES
            .iter()
            .map(|(from, _, _)| format!("{PREFIX}{from}"))
            .chain(NOTICES.iter().map(|(from, _)| (*from).to_owned()))
            .chain([format!("{PREFIX}onnxruntime_pybind11_state.so")]);
        for name in names {
            if skip.is_some_and(|s| name.ends_with(s)) {
                continue;
            }
            zip.start_file(&name, options).expect("entry");
            zip.write_all(name.as_bytes()).expect("data");
        }
        zip.finish().expect("finish");
    }

    #[cfg(not(windows))]
    #[test]
    fn keeps_only_the_libraries_and_their_licences() {
        let tmp = std::env::temp_dir().join(format!("rustnvr-openvino-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("tmp");
        let wheel = tmp.join("ov.whl");
        fake_wheel(&wheel, None);
        let data = tmp.join("data");
        assert_eq!(installed(&data), None);
        extract(&wheel, &dir(&data)).expect("extract");
        let lib = installed(&data).expect("installed");
        assert!(!current(&data), "no version written by extract alone");
        std::fs::write(dir(&data).join("version"), version_marker()).expect("version");
        assert!(current(&data));
        assert_eq!(lib, dir(&data).join("libonnxruntime.so"));
        assert_eq!(
            std::fs::read(&lib).expect("lib"),
            format!("{PREFIX}libonnxruntime.so.1.24.1").into_bytes()
        );
        // The Python module is left out; the aliases point to the files.
        assert!(!dir(&data).join("onnxruntime_pybind11_state.so").exists());
        assert!(dir(&data).join("LICENSE-onnxruntime").is_file());
        assert_eq!(
            std::fs::read(dir(&data).join("libopenvino.so")).expect("alias"),
            format!("{PREFIX}libopenvino.so.2541").into_bytes()
        );
        // A package that lacks a library is refused.
        let broken = tmp.join("broken.whl");
        fake_wheel(&broken, Some("libopenvino_intel_gpu_plugin.so"));
        let err = extract(&broken, &tmp.join("other")).expect_err("incomplete");
        assert!(err.contains("libopenvino_intel_gpu_plugin.so"), "{err}");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[cfg(windows)]
    fn write_fake_zip(path: &Path, names: impl IntoIterator<Item = String>, skip: Option<&str>) {
        let file = std::fs::File::create(path).expect("wheel");
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        for name in names {
            if skip.is_some_and(|s| name.ends_with(s)) {
                continue;
            }
            zip.start_file(&name, options).expect("entry");
            zip.write_all(name.as_bytes()).expect("data");
        }
        zip.finish().expect("finish");
    }

    #[cfg(windows)]
    #[test]
    fn keeps_only_the_windows_dlls_and_their_licences() {
        let tmp = std::env::temp_dir().join(format!("rustnvr-openvino-win-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).expect("tmp");
        let ort_wheel = tmp.join("ort.whl");
        let ov_wheel = tmp.join("ov.whl");
        let ort_names = || {
            ORT_WIN_FILES
                .iter()
                .map(|n| format!("{PREFIX}{n}"))
                .chain(NOTICES.iter().map(|(from, _)| (*from).to_owned()))
                .chain([format!("{PREFIX}onnxruntime_pybind11_state.pyd")])
        };
        let ov_names = || {
            OV_WIN_FILES
                .iter()
                .map(|n| format!("{OV_WIN_PREFIX}{n}"))
                .chain(OV_WIN_NOTICES.iter().map(|(from, _)| (*from).to_owned()))
                .chain([format!("{OV_WIN_PREFIX}openvino.lib")])
        };
        write_fake_zip(&ort_wheel, ort_names(), None);
        write_fake_zip(&ov_wheel, ov_names(), None);

        let data = tmp.join("data");
        assert_eq!(installed(&data), None);
        extract_windows(&ort_wheel, &ov_wheel, &dir(&data)).expect("extract");
        let lib = installed(&data).expect("installed");
        assert!(!current(&data), "no version written by extract alone");
        std::fs::write(dir(&data).join("version"), version_marker()).expect("version");
        assert!(current(&data));
        assert_eq!(lib, dir(&data).join("onnxruntime.dll"));
        assert!(!dir(&data).join("onnxruntime_pybind11_state.pyd").exists());
        assert!(!dir(&data).join("openvino.lib").exists());
        assert!(dir(&data).join("LICENSE-onnxruntime").is_file());
        assert!(dir(&data).join("LICENSE-openvino").is_file());

        // A wheel missing a required DLL is refused.
        let broken = tmp.join("broken_ov.whl");
        write_fake_zip(&broken, ov_names(), Some("openvino_intel_gpu_plugin.dll"));
        let err = extract_windows(&ort_wheel, &broken, &tmp.join("other")).expect_err("incomplete");
        assert!(err.contains("openvino_intel_gpu_plugin.dll"), "{err}");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
