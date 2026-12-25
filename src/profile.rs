use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileMode {
    /// Ordinary browsing: `%LOCALAPPDATA%\kitbw\User Data`
    PersistentDefault,
    /// Explicit profile directory (`--profile-dir <path>` or `--user-data-dir <path>`)
    ExplicitDir(PathBuf),
    /// Per-PID temporary profile (`--ephemeral-profile`): `%TEMP%\kitbw_wv2_udf_<PID>`
    EphemeralPerProcess,
    /// Shared InPrivate WebView2 directory (`%LOCALAPPDATA%\kitbw\InPrivate`), used with
    /// `ICoreWebView2ControllerOptions::SetIsInPrivateModeEnabled(true)` so zero `%TEMP%` folders are created.
    InPrivateShared,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileErrorKind {
    ProfileInUse,
    PathUnwritableOrUnavailable,
}

#[derive(Debug, Clone)]
pub struct ProfileError {
    pub kind: ProfileErrorKind,
    pub path: String,
    pub message: String,
}

impl std::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

pub struct ProfileGuard {
    pub mode: ProfileMode,
    pub user_data_folder: PathBuf,
    pub lock_file_path: PathBuf,
    _lock_file: Option<File>,
}

impl ProfileGuard {
    pub fn user_data_folder_str(&self) -> String {
        self.user_data_folder.to_string_lossy().into_owned()
    }

    pub fn mode_label(&self) -> &'static str {
        match self.mode {
            ProfileMode::PersistentDefault => "persistent_local_app_data",
            ProfileMode::ExplicitDir(_) => "explicit_profile_dir",
            ProfileMode::EphemeralPerProcess => "ephemeral_temp_profile",
            ProfileMode::InPrivateShared => "inprivate_shared",
        }
    }
}

/// Resolves the target WebView2 user data directory according to `mode`, validates that the path
/// can be created and written, and acquires an exclusive OS-level profile lock (`kitbw_profile.lock`,
/// `dwShareMode = 0`) so concurrent `kitbw` instances targeting the same profile fail predictably.
/// Never falls back silently to a temporary profile when the requested profile is locked or unwritable.
pub fn resolve_and_lock_profile(
    mode: &ProfileMode,
    local_app_data_override: Option<&Path>,
) -> Result<ProfileGuard, ProfileError> {
    let target_dir = match mode {
        ProfileMode::PersistentDefault => {
            let base = if let Some(ov) = local_app_data_override {
                ov.to_path_buf()
            } else {
                match std::env::var_os("LOCALAPPDATA") {
                    Some(val) if !val.is_empty() => PathBuf::from(val),
                    _ => {
                        return Err(ProfileError {
                            kind: ProfileErrorKind::PathUnwritableOrUnavailable,
                            path: "%LOCALAPPDATA%".to_string(),
                            message: "Unable to resolve persistent profile directory: LOCALAPPDATA environment variable is missing or empty. Refusing to fall back to a temporary profile.".to_string(),
                        });
                    }
                }
            };
            if !base.is_absolute() {
                return Err(ProfileError {
                    kind: ProfileErrorKind::PathUnwritableOrUnavailable,
                    path: base.to_string_lossy().into_owned(),
                    message: format!(
                        "Unable to resolve persistent profile directory: LOCALAPPDATA path '{}' is not an absolute path.",
                        base.display()
                    ),
                });
            }
            base.join("kitbw").join("User Data")
        }
        ProfileMode::ExplicitDir(dir) => {
            let s = dir.to_string_lossy();
            if s.trim().is_empty() {
                return Err(ProfileError {
                    kind: ProfileErrorKind::PathUnwritableOrUnavailable,
                    path: String::new(),
                    message: "Explicit profile directory (--profile-dir) cannot be empty."
                        .to_string(),
                });
            }
            dir.clone()
        }
        ProfileMode::EphemeralPerProcess => {
            std::env::temp_dir().join(format!("kitbw_wv2_udf_{}", std::process::id()))
        }
        ProfileMode::InPrivateShared => {
            let base = if let Some(ov) = local_app_data_override {
                ov.to_path_buf()
            } else {
                match std::env::var_os("LOCALAPPDATA") {
                    Some(val) if !val.is_empty() => PathBuf::from(val),
                    _ => std::env::temp_dir(),
                }
            };
            base.join("kitbw").join("InPrivate")
        }
    };

    let display_path = target_dir.to_string_lossy().into_owned();

    // Check if target_dir already exists as a regular file instead of a directory
    if let Ok(meta) = fs::metadata(&target_dir)
        && !meta.is_dir()
    {
        return Err(ProfileError {
            kind: ProfileErrorKind::PathUnwritableOrUnavailable,
            path: display_path.clone(),
            message: format!(
                "Profile path '{display_path}' exists as a file rather than a directory. Refusing to fall back to a temporary profile."
            ),
        });
    }

    if let Err(err) = fs::create_dir_all(&target_dir) {
        return Err(ProfileError {
            kind: ProfileErrorKind::PathUnwritableOrUnavailable,
            path: display_path.clone(),
            message: format!(
                "Profile directory '{display_path}' could not be created or accessed ({err}). Refusing to fall back to a temporary profile."
            ),
        });
    }

    // Verify write capability in the profile directory before locking
    let probe_path = target_dir.join(format!(".kitbw_write_probe_{}", std::process::id()));
    match OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&probe_path)
    {
        Ok(mut f) => {
            if let Err(err) = f.write_all(b"ok") {
                let _ = fs::remove_file(&probe_path);
                return Err(ProfileError {
                    kind: ProfileErrorKind::PathUnwritableOrUnavailable,
                    path: display_path.clone(),
                    message: format!(
                        "Profile directory '{display_path}' is not writable ({err}). Refusing to fall back to a temporary profile."
                    ),
                });
            }
            drop(f);
            let _ = fs::remove_file(&probe_path);
        }
        Err(err) => {
            return Err(ProfileError {
                kind: ProfileErrorKind::PathUnwritableOrUnavailable,
                path: display_path.clone(),
                message: format!(
                    "Profile directory '{display_path}' is not writable ({err}). Refusing to fall back to a temporary profile."
                ),
            });
        }
    }

    if matches!(mode, ProfileMode::InPrivateShared) {
        return Ok(ProfileGuard {
            mode: mode.clone(),
            user_data_folder: target_dir,
            lock_file_path: PathBuf::new(),
            _lock_file: None,
        });
    }

    let lock_file_path = target_dir.join("kitbw_profile.lock");
    // Acquire exclusive lock (share_mode(0) = no sharing on Windows).
    // The OS kernel releases the handle automatically when this kitbw process exits.
    match OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(&lock_file_path)
    {
        Ok(mut lock_file) => {
            let _ = lock_file.set_len(0);
            let _ = writeln!(lock_file, "pid={}", std::process::id());
            let _ = lock_file.flush();
            Ok(ProfileGuard {
                mode: mode.clone(),
                user_data_folder: target_dir,
                lock_file_path,
                _lock_file: Some(lock_file),
            })
        }
        Err(err) => {
            // ERROR_SHARING_VIOLATION (32) or ERROR_LOCK_VIOLATION (33) indicates another kitbw instance holds the profile lock.
            let raw = err.raw_os_error().unwrap_or(0);
            if raw == 32 || raw == 33 {
                Err(ProfileError {
                    kind: ProfileErrorKind::ProfileInUse,
                    path: display_path.clone(),
                    message: format!(
                        "Profile in use: another kitbw instance already owns the profile at '{display_path}' (OS error {raw}). Close the existing kitbw window or specify an isolated --profile-dir."
                    ),
                })
            } else {
                Err(ProfileError {
                    kind: ProfileErrorKind::PathUnwritableOrUnavailable,
                    path: display_path.clone(),
                    message: format!(
                        "Unable to lock profile file '{}' ({err}). Refusing to fall back to a temporary profile.",
                        lock_file_path.display()
                    ),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_persistent_profile_resolution_and_contention_lock() {
        let tmp_base =
            std::env::temp_dir().join(format!("kitbw_unit_profile_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp_base);

        // 1. Resolve persistent profile under overridden LocalAppData
        let guard1 = resolve_and_lock_profile(&ProfileMode::PersistentDefault, Some(&tmp_base))
            .expect("First instance should acquire persistent profile lock");
        assert!(
            guard1
                .user_data_folder
                .ends_with(Path::new("kitbw").join("User Data"))
        );
        assert!(guard1.lock_file_path.exists());

        // 2. Second concurrent attempt on the same profile must fail with ProfileInUse
        let second_attempt =
            resolve_and_lock_profile(&ProfileMode::PersistentDefault, Some(&tmp_base));
        match second_attempt {
            Err(err) => {
                assert_eq!(err.kind, ProfileErrorKind::ProfileInUse);
            }
            Ok(_) => panic!("Expected second instance on same profile to fail with ProfileInUse"),
        }

        // 3. Dropping guard1 releases the OS handle, allowing a subsequent launch to succeed
        drop(guard1);
        let guard2 = resolve_and_lock_profile(&ProfileMode::PersistentDefault, Some(&tmp_base))
            .expect("Subsequent launch after first instance exits should acquire lock");
        drop(guard2);

        let _ = fs::remove_dir_all(&tmp_base);
    }

    #[test]
    fn test_unwritable_profile_path_fails_without_fallback() {
        let tmp_base =
            std::env::temp_dir().join(format!("kitbw_unit_unwritable_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp_base);
        fs::create_dir_all(&tmp_base).expect("create temp test dir");

        // Create a regular file where the profile directory is requested
        let blocking_file = tmp_base.join("not_a_directory_file");
        File::create(&blocking_file).expect("create blocking file");

        let res = resolve_and_lock_profile(&ProfileMode::ExplicitDir(blocking_file), None);
        match res {
            Err(err) => {
                assert_eq!(err.kind, ProfileErrorKind::PathUnwritableOrUnavailable);
            }
            Ok(_) => panic!("Expected unwritable file-backed profile path to fail"),
        }

        let _ = fs::remove_dir_all(&tmp_base);
    }
}
