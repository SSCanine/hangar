//! Never attach to, resume or reconfigure the worker that can make changes.
//! Both callers use this one-shot route. There is no approval argument.
use serde::Deserialize;
#[path = "../../packages/core/plan_worker.rs"]
mod worker;
use std::path::Path;
use std::process::Command;

#[derive(Deserialize)]
pub struct PlanRequest {
    run_id: String,
    engine: String,
    cwd: String,
    prompt: String,
    #[serde(default)]
    account: String,
    #[serde(default)]
    model: String,
}

const CLAUDE: &[&str] = &[
    "-p",
    "--safe-mode",
    "--restricted",
    "--permission-mode",
    "plan",
    "--strict-mcp-config",
    "--no-session-persistence",
    "--disable-slash-commands",
    "--tools",
    "Read,Glob,Grep",
];
const CODEX: &[&str] = &[
    "exec",
    "--ephemeral",
    "--ignore-user-config",
    "--ignore-rules",
    "--skip-git-repo-check",
    "--sandbox",
    "read-only",
    "-c",
    "approval_policy=\"never\"",
    "-c",
    "web_search=\"disabled\"",
    "-c",
    "windows.sandbox=\"unelevated\"",
    "-c",
    "mcp_servers={}",
    "-c",
    "project_root_markers=[]",
    "-c",
    "project_doc_max_bytes=0",
    "--disable",
    "apps",
    "--disable",
    "plugins",
    "--disable",
    "hooks",
    "--disable",
    "browser_use",
    "--disable",
    "computer_use",
    "--disable",
    "multi_agent",
    "--disable",
    "multi_agent_v2",
    "--disable",
    "image_generation",
    "--disable",
    "memories",
];

fn run(req: PlanRequest, active: worker::Run) -> Result<String, String> {
    let folder = Path::new(&req.cwd);
    if !folder.is_absolute()
        || !folder.is_dir()
        || req.prompt.trim().is_empty()
        || req.prompt.len() > 128_000
    {
        return Err("Choose an existing folder and a shorter, nonempty message.".into());
    }
    let mut cmd: Command = match req.engine.as_str() {
        "claude" => {
            let mut c = crate::chats::claude_cmd();
            c.args(CLAUDE);
            c
        }
        "codex" => {
            let mut c = crate::accounts::codex(
                req.account.parse().map_err(|_| "Choose a Codex profile.")?,
            )?;
            // An empty table override alone can merge with existing server entries.
            // Ignore the user profile, limit project discovery and refuse workspace
            // tool definitions before launching the CLI.
            let config = folder.join(".codex").join("config.toml");
            match std::fs::read_to_string(config) {
                Ok(text) if text.contains("mcp_servers") || text.contains("\\u") || text.contains("\\U") =>
                    return Err("This folder has custom tool settings. Cannot isolate a read-only Codex plan.".into()),
                Err(e) if e.kind() != std::io::ErrorKind::NotFound =>
                    return Err("Cannot check the project's tool settings.".into()),
                _ => {}
            }
            c.args(CODEX);
            if !req.model.is_empty() {
                if !req
                    .model
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                    || req.model.starts_with('-')
                {
                    return Err("Invalid model.".into());
                }
                c.args(["--model", &req.model]);
            }
            c.arg("-");
            c
        }
        _ => return Err("Choose Claude or Codex.".into()),
    };
    // A local shell profile or an API key must not silently switch billing.
    for key in [
        "ANTHROPIC_API_KEY",
        "OPENAI_API_KEY",
        "CODEX_API_KEY",
        "CODEX_ACCESS_TOKEN",
        "CODEX_THREAD_ID",
        "OPENAI_BASE_URL",
        "ANTHROPIC_BASE_URL",
    ] {
        cmd.env_remove(key);
    }
    cmd.current_dir(folder);
    worker::execute(&active, cmd, req.prompt)
}

#[tauri::command]
pub async fn chat_plan(request: PlanRequest) -> Result<String, String> {
    let active = worker::Run::register(request.run_id.clone())?;
    tauri::async_runtime::spawn_blocking(move || run(request, active))
        .await
        .map_err(|_| "Planning interrupted.")?
}

#[tauri::command]
pub fn stop_plan(run_id: String) -> bool {
    worker::stop(&run_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn planning_never_resumes_a_worker() {
        for args in [CLAUDE, CODEX] {
            assert!(!args
                .iter()
                .any(|a| a.contains("resume") || a.contains("bypass")));
        }
        assert!(CLAUDE.contains(&"--strict-mcp-config"));
        assert!(CLAUDE.contains(&"--safe-mode"));
        assert!(CLAUDE
            .windows(2)
            .any(|x| x == ["--tools", "Read,Glob,Grep"]));
        assert!(CLAUDE
            .windows(2)
            .any(|x| x == ["--permission-mode", "plan"]));
        assert!(CODEX.contains(&"windows.sandbox=\"unelevated\""));
        assert!(CODEX.contains(&"--ignore-user-config"));
        assert!(CODEX.contains(&"mcp_servers={}"));
        assert!(CODEX.windows(2).any(|x| x == ["--sandbox", "read-only"]));
        for name in ["apps", "hooks", "plugins", "computer_use", "browser_use"] {
            assert!(CODEX.windows(2).any(|x| x == ["--disable", name]));
        }
    }
}
