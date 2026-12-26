use std::{
    env,
    path::PathBuf,
    process::{Command, Stdio},
};

fn resolve(name: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}

pub(crate) fn cli(engine: &str) -> Result<Command, String> {
    let mut cmd = match engine {
        "claude" => Command::new(
            resolve("claude.exe").ok_or("Install native Claude Code and restart Hangar.")?,
        ),
        "codex" => {
            // Keep the native process handle so Stop reaches the running CLI.
            let (arch, target) = if cfg!(target_arch = "aarch64") {
                ("arm64", "aarch64-pc-windows-msvc")
            } else {
                ("x64", "x86_64-pc-windows-msvc")
            };
            let path = resolve("codex.exe")
                .or_else(|| {
                    [
                        "node_modules/@openai/codex/node_modules/@openai",
                        "node_modules/@openai",
                    ]
                    .into_iter()
                    .find_map(|base| {
                        resolve(&format!(
                            "{base}/codex-win32-{arch}/vendor/{target}/bin/codex.exe"
                        ))
                    })
                })
                .ok_or(
                    "Install the native Codex CLI or its Windows npm package and restart Hangar.",
                )?;
            Command::new(path)
        }
        _ => return Err("Unknown assistant.".into()),
    };
    cmd.current_dir(PathBuf::from(
        env::var_os("USERPROFILE").ok_or("No profile folder.")?,
    ));
    Ok(cmd)
}

pub(crate) fn codex_home(profile: u8) -> Result<PathBuf, String> {
    if !matches!(profile, 1 | 2) {
        return Err("Choose a Codex account.".into());
    }
    let base = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or("Local app data is unavailable.")?;
    Ok(base
        .join("app.hangar.desktop")
        .join("codex")
        .join(profile.to_string()))
}

pub(crate) fn codex(profile: u8) -> Result<Command, String> {
    let mut cmd = cli("codex")?;
    let dir = codex_home(profile)?;
    std::fs::create_dir_all(&dir).map_err(|_| "Cannot open the local Codex profile.")?;
    cmd.env("CODEX_HOME", dir);
    for key in [
        "OPENAI_API_KEY",
        "CODEX_API_KEY",
        "CODEX_ACCESS_TOKEN",
        "OPENAI_BASE_URL",
        "CODEX_THREAD_ID",
        "CODEX_INTERNAL_ORIGINATOR_OVERRIDE",
    ] {
        cmd.env_remove(key);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    Ok(cmd)
}

pub(crate) fn connected(profile: u8) -> Result<bool, String> {
    codex(profile)?
        .args(["login", "status"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .map_err(|_| "Cannot check Codex sign-in.".into())
}

#[tauri::command]
pub async fn codex_connected(profile: u8) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || connected(profile))
        .await
        .map_err(|_| "Sign-in check interrupted.")?
}

// Authentication belongs to the provider CLI. Never relay its output or credentials.
#[tauri::command]
pub async fn assistant_login(engine: String, profile: Option<u8>) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut cmd = if engine == "codex" {
            let account = profile.ok_or("Choose a Codex account.")?;
            if connected(account)? {
                return Err(
                    "This account is connected. Choose the other slot for another login.".into(),
                );
            }
            codex(account)?
        } else {
            cli(&engine)?
        };
        if engine == "claude" {
            cmd.arg("auth");
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let status = cmd
            .arg("login")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|_| "Could not start sign-in. Check your CLI installation.")?;
        if status.success() && (engine != "codex" || connected(profile.ok_or("Missing account.")?)?)
        {
            Ok(())
        } else {
            Err("Sign-in did not finish. Try signing in from a terminal.".to_string())
        }
    })
    .await
    .map_err(|_| "Sign-in interrupted.")?
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_unknown_program() {
        assert!(super::cli("cmd.exe").is_err());
        assert!(super::codex_home(0).is_err());
        assert!(super::codex_home(3).is_err());
        assert_ne!(super::codex_home(1).unwrap(), super::codex_home(2).unwrap());
    }
}
