//! Extraction of the embedded adb into a per-version cache directory.
//!
//! Linux: `$XDG_CACHE_HOME/touchctl/adb/<build>-<fingerprint>/adb`.
//! Windows: `%LOCALAPPDATA%\TouchCTL\adb\<build>-<fingerprint>\adb.exe`, with
//! both DLLs in the same folder so the server loads them from there.
//!
//! A file whose sha256 matches the embedded one is kept as is; anything
//! else is rewritten through a temporary file in the same directory and an
//! atomic rename, so a reader never sees a half-written adb.

use super::embedded::{AdbBundle, EmbeddedFile};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug)]
pub struct Extracted {
    pub dir: PathBuf,
    pub executable: PathBuf,
    /// Files (re)written by this call; empty when the cache was already valid.
    pub written: Vec<&'static str>,
}

/// `.../touchctl/adb` (Linux) or `...\TouchCTL\adb` (Windows).
pub fn default_root() -> Option<PathBuf> {
    let app = if cfg!(windows) {
        "TouchCTL"
    } else {
        "touchctl"
    };
    dirs::cache_dir().map(|d| d.join(app).join("adb"))
}

pub fn ensure_extracted(root: &Path, bundle: &AdbBundle) -> io::Result<Extracted> {
    let exe = bundle.executable().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "this build has no embedded adb for this platform",
        )
    })?;
    let dir = root.join(bundle.dir_name());
    fs::create_dir_all(&dir)?;

    let mut written = Vec::new();
    for file in bundle.files {
        if !is_valid(&dir.join(file.name), file) {
            write_atomic(&dir, file)?;
            written.push(file.name);
        }
    }
    prune_other_versions(root, &dir);

    Ok(Extracted {
        executable: dir.join(exe.name),
        dir,
        written,
    })
}

fn is_valid(path: &Path, file: &EmbeddedFile) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() != file.len as u64 {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if file.executable && meta.permissions().mode() & 0o111 == 0 {
            return false;
        }
    }
    sha256_file(path).is_ok_and(|h| h == file.sha256)
}

fn write_atomic(dir: &Path, file: &EmbeddedFile) -> io::Result<()> {
    let data = miniz_oxide::inflate::decompress_to_vec(file.deflated).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("embedded {} is corrupt: {e:?}", file.name),
        )
    })?;
    if data.len() != file.len || sha256_hex(&data) != file.sha256 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("embedded {} does not match its sha256", file.name),
        ));
    }

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let tmp = dir.join(format!(".{}.tmp-{}-{nanos}", file.name, std::process::id()));
    let result = (|| {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(if file.executable { 0o755 } else { 0o644 });
        }
        let mut out = opts.open(&tmp)?;
        out.write_all(&data)?;
        #[cfg(unix)]
        {
            // The umask may have dropped bits from the create mode.
            use std::os::unix::fs::PermissionsExt;
            let mode = if file.executable { 0o755 } else { 0o644 };
            out.set_permissions(fs::Permissions::from_mode(mode))?;
        }
        out.sync_all()?;
        drop(out);
        fs::rename(&tmp, dir.join(file.name))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Removes older `<build>-<fingerprint>` directories. Failures are ignored:
/// on Windows an old adb.exe may still be running as the server.
fn prune_other_versions(root: &Path, keep: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path != keep && path.is_dir() && looks_like_version_dir(&entry.file_name()) {
            let _ = fs::remove_dir_all(&path);
        }
    }
}

fn looks_like_version_dir(name: &std::ffi::OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };
    match name.rsplit_once('-') {
        Some((build, fp)) => {
            !build.is_empty() && fp.len() == 12 && fp.bytes().all(|b| b.is_ascii_hexdigit())
        }
        None => false,
    }
}

fn sha256_file(path: &Path) -> io::Result<String> {
    let mut f = fs::File::open(path)?;
    let mut h = Sha256::new();
    io::copy(&mut f, &mut h)?;
    Ok(hex(&h.finalize()))
}

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leak_file(name: &str, executable: bool, content: &[u8]) -> EmbeddedFile {
        EmbeddedFile {
            name: Box::leak(name.to_owned().into_boxed_str()),
            executable,
            len: content.len(),
            sha256: Box::leak(sha256_hex(content).into_boxed_str()),
            deflated: Box::leak(
                miniz_oxide::deflate::compress_to_vec(content, 6).into_boxed_slice(),
            ),
        }
    }

    fn bundle(
        build: &'static str,
        fingerprint: &'static str,
        files: Vec<EmbeddedFile>,
    ) -> AdbBundle {
        AdbBundle {
            build,
            fingerprint,
            files: Box::leak(files.into_boxed_slice()),
        }
    }

    fn sample() -> AdbBundle {
        let adb: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        bundle(
            "34.0.4-10411341",
            "0123456789ab",
            vec![
                leak_file("adb", true, &adb),
                leak_file("AdbWinApi.dll", false, b"dll bytes"),
            ],
        )
    }

    fn no_temp_files(dir: &Path) -> bool {
        fs::read_dir(dir)
            .unwrap()
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().contains(".tmp-"))
    }

    #[test]
    fn extracts_into_versioned_dir_named_by_fingerprint() {
        let root = tempfile::tempdir().unwrap();
        let b = sample();
        let x = ensure_extracted(root.path(), &b).unwrap();
        assert_eq!(x.dir, root.path().join("34.0.4-10411341-0123456789ab"));
        assert_eq!(x.executable, x.dir.join("adb"));
        assert_eq!(x.written, vec!["adb", "AdbWinApi.dll"]);
        assert_eq!(sha256_file(&x.executable).unwrap(), b.files[0].sha256);
        assert_eq!(fs::read(x.dir.join("AdbWinApi.dll")).unwrap(), b"dll bytes");
        assert!(no_temp_files(&x.dir));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&x.executable).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o755);
        }
    }

    #[test]
    fn keeps_a_valid_cache_untouched() {
        let root = tempfile::tempdir().unwrap();
        let b = sample();
        let first = ensure_extracted(root.path(), &b).unwrap();
        let mtime = fs::metadata(&first.executable).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let again = ensure_extracted(root.path(), &b).unwrap();
        assert!(again.written.is_empty());
        assert_eq!(
            fs::metadata(&again.executable).unwrap().modified().unwrap(),
            mtime
        );
    }

    #[test]
    fn rewrites_a_file_whose_sha256_differs() {
        let root = tempfile::tempdir().unwrap();
        let b = sample();
        let x = ensure_extracted(root.path(), &b).unwrap();

        // Same length, one byte changed: only the hash can tell.
        let mut bytes = fs::read(&x.executable).unwrap();
        bytes[1234] ^= 0xff;
        fs::write(&x.executable, &bytes).unwrap();
        // Truncated companion file.
        fs::write(x.dir.join("AdbWinApi.dll"), b"dll").unwrap();

        let again = ensure_extracted(root.path(), &b).unwrap();
        assert_eq!(again.written, vec!["adb", "AdbWinApi.dll"]);
        assert_eq!(sha256_file(&x.executable).unwrap(), b.files[0].sha256);
        assert_eq!(fs::read(x.dir.join("AdbWinApi.dll")).unwrap(), b"dll bytes");
        assert!(no_temp_files(&x.dir));
    }

    #[cfg(unix)]
    #[test]
    fn restores_a_missing_execute_bit() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let b = sample();
        let x = ensure_extracted(root.path(), &b).unwrap();
        fs::set_permissions(&x.executable, fs::Permissions::from_mode(0o644)).unwrap();
        let again = ensure_extracted(root.path(), &b).unwrap();
        assert_eq!(again.written, vec!["adb"]);
        let mode = fs::metadata(&x.executable).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
    }

    #[test]
    fn new_fingerprint_gets_its_own_dir_and_prunes_old_ones() {
        let root = tempfile::tempdir().unwrap();
        let old = ensure_extracted(root.path(), &sample()).unwrap();
        let unrelated = root.path().join("keep-me");
        fs::create_dir(&unrelated).unwrap();

        let newer = bundle(
            "35.0.0-11111111",
            "ba9876543210",
            vec![leak_file("adb", true, b"newer adb")],
        );
        let x = ensure_extracted(root.path(), &newer).unwrap();
        assert_eq!(x.dir, root.path().join("35.0.0-11111111-ba9876543210"));
        assert!(!old.dir.exists());
        assert!(unrelated.exists());
    }

    #[test]
    fn refuses_a_blob_that_does_not_match_its_hash() {
        let root = tempfile::tempdir().unwrap();
        let mut f = leak_file("adb", true, b"real content");
        f.sha256 = Box::leak(sha256_hex(b"other").into_boxed_str());
        let b = bundle("1", "000000000000", vec![f]);
        let err = ensure_extracted(root.path(), &b).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        let dir = root.path().join(b.dir_name());
        assert!(!dir.join("adb").exists());
        assert!(no_temp_files(&dir));
    }

    #[test]
    fn empty_bundle_is_unsupported() {
        let root = tempfile::tempdir().unwrap();
        let b = bundle("", "", vec![]);
        assert_eq!(
            ensure_extracted(root.path(), &b).unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
    }
}
