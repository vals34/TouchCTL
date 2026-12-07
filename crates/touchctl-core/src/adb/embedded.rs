//! Blobs prepared by `build.rs`: adb for the target OS (deflate-compressed,
//! empty on other platforms), its NOTICE, and the scrcpy-server jar.

/// One file of the adb bundle, extracted next to the others in the cache.
#[derive(Debug, Clone, Copy)]
pub struct EmbeddedFile {
    pub name: &'static str,
    pub executable: bool,
    /// Size once inflated.
    pub len: usize,
    /// Hex sha256 of the inflated content.
    pub sha256: &'static str,
    pub deflated: &'static [u8],
}

/// The adb executable and its companion files (DLLs on Windows).
#[derive(Debug, Clone, Copy)]
pub struct AdbBundle {
    /// `34.0.4-10411341`.
    pub build: &'static str,
    /// Short digest of every file's sha256, part of the cache directory name.
    pub fingerprint: &'static str,
    pub files: &'static [EmbeddedFile],
}

impl AdbBundle {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Directory name inside the cache: `<build>-<fingerprint>`.
    pub fn dir_name(&self) -> String {
        format!("{}-{}", self.build, self.fingerprint)
    }

    pub fn executable(&self) -> Option<&EmbeddedFile> {
        self.files.iter().find(|f| f.executable)
    }
}

mod generated {
    use super::EmbeddedFile;
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

pub use generated::{SCRCPY_SERVER, SCRCPY_SERVER_VERSION};

/// Reads every embedded blob so the linker keeps it in the release binary.
/// `main` calls this on every launch. The returned value is only a mix of
/// lengths and pointers.
#[inline(never)]
pub fn embedded_anchor() -> usize {
    let mut n = 0usize;
    let server = std::hint::black_box(SCRCPY_SERVER);
    n = n.wrapping_add(server.len());
    n = n.wrapping_add(server.as_ptr() as usize);
    for file in std::hint::black_box(ADB.files) {
        let bytes = std::hint::black_box(file.deflated);
        n = n.wrapping_add(bytes.len());
        n = n.wrapping_add(bytes.as_ptr() as usize);
    }
    let notice = std::hint::black_box(generated::ADB_NOTICE_DEFLATED);
    n = n.wrapping_add(notice.len());
    n = n.wrapping_add(notice.as_ptr() as usize);
    n
}

pub const ADB: AdbBundle = AdbBundle {
    build: generated::ADB_BUILD,
    fingerprint: generated::ADB_FINGERPRINT,
    files: generated::ADB_FILES,
};

/// Platform-Tools NOTICE.txt (licenses of adb and what it links).
pub fn adb_notice() -> String {
    if generated::ADB_NOTICE_DEFLATED.is_empty() {
        return String::new();
    }
    miniz_oxide::inflate::decompress_to_vec(generated::ADB_NOTICE_DEFLATED)
        .map(|v| String::from_utf8_lossy(&v).into_owned())
        .unwrap_or_default()
}
