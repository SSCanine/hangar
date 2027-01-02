use tauri::Manager;

mod attach;
mod cache;
mod chat_colors;
mod chat_names;
mod chat_projects;
mod chat_requests;
mod chat_search;
mod chat_thumbs;
mod picture_clean;
mod pictures;
mod accounts;
mod codex_meter;
mod chats;
mod planning;
mod dots;
mod dot_mail;
mod closeout;
mod combo;
mod crew_app;
mod duet_log;
mod fsx;
mod gcal;
mod handoffs;
mod pty;
#[path = "../../packages/core/voice_bridge.rs"]
mod voice_bridge;
mod assistant;
mod sessions;
mod inbox;
mod monitor;
mod notes;
mod notices;
mod overview;
mod levels;
mod local_files;
mod lock;
mod panel;
mod pcsound;
mod ptt;
mod push;
mod phone;
mod preview;
mod sound_picker;
mod procs;
mod programs;
mod recent;
mod voice;
mod voice_address;
mod voice_keep;
mod registry;
mod remote;
mod roles;
mod sound;
mod system;
mod tasks;
mod tokens;
mod toolproxy;
mod uploads;
mod tools;
mod update;
mod usage;
mod bin;
mod child_tree;
mod close_review;
mod codex_ask;
mod wipe;

/// `hangar.exe task ...`: the task list from a terminal or a Claude Code session. main() calls this
/// before anything else, so a command never reaches the single-instance plugin or opens a window.
/// Returns the exit code, or None when the arguments aren't a `task` command.
pub fn cli(args: &[String]) -> Option<i32> {
    let (out, code) = match args.get(1).map(String::as_str) {
        Some("task") => {
            attach_console();
            let store = tasks::Tasks::new(tasks::default_dir().join("tasks.json"));
            match tasks::parse(&args[2..]) {
                // In a Codex chat's sandbox the running Hangar writes the list.
                Ok(cmd) => chat_requests::task(&args[2..]).unwrap_or_else(|| tasks::run(&store, cmd)),
                Err(e) => (format!("{e}\n\n{}", tasks::USAGE), 2),
            }
        }
        // `hangar.exe crew say --link <id> "<text>"`: a Claude chat messages its partner Claude
        // through the running Hangar (see crates/crew/src/outbox.rs).
        Some("crew") => {
            attach_console();
            crew::outbox::cli(&crew_app::cli_dir(&context().config().identifier), &args[2..])
        }
        // `hangar.exe chats new ...` and `hangar.exe update`: a chat asks the running Hangar.
        Some("chats" | "update" | "preview") => {
            attach_console();
            chat_requests::cli(&args[1..])
        }
        _ => return None,
    };
    use std::io::Write;
    if code == 0 {
        let mut o = std::io::stdout().lock();
        let _ = writeln!(o, "{out}");
        let _ = o.flush();
    } else {
        let mut e = std::io::stderr().lock();
        let _ = writeln!(e, "{out}");
        let _ = e.flush();
    }
    Some(code)
}

/// A release build is a Windows (GUI) program, so a terminal that runs it gives it no output
/// handles. Then borrow the calling terminal's console. When output is piped or redirected (a
/// Claude Code Bash call, `| more`), the handles are already there and are kept as they are.
#[cfg(windows)]
fn attach_console() {
    use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING};
    use windows_sys::Win32::System::Console::{AttachConsole, GetStdHandle, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};
    let bad = |h: HANDLE| h.is_null() || h == INVALID_HANDLE_VALUE;
    // SAFETY: plain Win32 calls on this process's own standard handles.
    unsafe {
        let (out, err) = (GetStdHandle(STD_OUTPUT_HANDLE), GetStdHandle(STD_ERROR_HANDLE));
        if !bad(out) && !bad(err) {
            return;
        }
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return;
        }
        let name: Vec<u16> = "CONOUT$\0".encode_utf16().collect();
        let con = CreateFileW(name.as_ptr(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut());
        if bad(con) {
            return;
        }
        if bad(out) {
            SetStdHandle(STD_OUTPUT_HANDLE, con);
        }
        if bad(err) {
            SetStdHandle(STD_ERROR_HANDLE, con);
        }
    }
}

#[cfg(not(windows))]
fn attach_console() {}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // The window library registers for raw keyboard input while a Hangar window is in front, and
        // Windows then skips this process's own low-level hooks: "Set button", Learn and the talk
        // button (ptt.rs) went deaf exactly while Settings was open. Hangar uses no device events.
        .device_event_filter(tauri::DeviceEventFilter::Always)
        // First: a second launch (a notification's hangar:// link) hands its link to this Hangar.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            match sessions::url_from_args(&argv) {
                Some(url) => sessions::deliver(app, url),
                None => sessions::deliver_focus(app),
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        // Global keys (the Sessions panel's and the voice hotkey's). Nothing is registered until
        // the user picks a key or turns the voice hotkey on.
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if !panel::on_shortcut(app, shortcut, event.state) {
                        voice::on_shortcut(app, shortcut, event.state);
                    }
                })
                .build(),
        )
        .manage(sessions::PendingUrl(std::sync::Mutex::new(sessions::url_from_args(&std::env::args().collect::<Vec<_>>()))))
        .setup(|app| {
            std::thread::spawn(sessions::register_protocol);
            pty::init(app.handle().clone());
            attach::install_drop_bridge(app.handle());
            let dir = app.path().app_data_dir().unwrap_or_else(|_| std::env::temp_dir().join("hangar"));
            notes::init(dir.clone());
            tasks::init(dir.clone());
            app.manage(crew_app::CrewState::new(dir.clone()));
            app.manage(gcal::Desk::new(&app.path().app_local_data_dir().unwrap_or_else(|_| dir.clone())));
            sound::start_watch(dir.clone());
            app.manage(remote::RemoteState::new(dir));
            remote::autostart(app.handle());
            remote::watch_replies(app.handle());
            crew_app::autostart(app.handle());
            tools::autostart(app.handle());
            chat_requests::start(app.handle().clone());
            codex_ask::start(app.handle().clone());
            notices::start(app.handle().clone());
            wipe::start_sweeper();
            panel::init(app.handle());
            voice::init(app.handle());
            Ok(())
        })
        .manage(assistant::Streams::default())
        .manage(hangar_local_chat::commands::Chats::new(|device| {
            match device {
                "pc" => Ok(hangar_local_chat::Server::pc()),
                _ => Err("Unknown device".into()),
            }
        }))
        .manage(panel::PanelState::default())
        .manage(voice::VoiceState::default())
        .invoke_handler(tauri::generate_handler![
            voice_bridge::launch_skydive,
            voice_bridge::voice_presence,
            crew_app::voice_private,
            chats::codex_chat::voice_connect,
            registry::registry_get,
            registry::registry_upsert,
            registry::registry_delete,
            tools::status_all,
            tools::tool_start,
            tools::tool_stop,
            tools::tool_focus,
            tools::tool_log,
            tools::tool_token,
            system::gpu_stats,
            system::sys_stats,
            monitor::proc_list,
            monitor::proc_kill,
            overview::system_overview,
            overview::open_system_app,
            system::projects_get,
            system::path_exists,
            system::open_folder,
            system::open_file,
            system::home_dir,
            system::clipboard_set,
            hangar_local_chat::commands::local_models,
            hangar_local_chat::commands::local_vision,
            hangar_local_chat::commands::local_reply,
            hangar_local_chat::commands::local_stop,
            assistant::llm_models,
            assistant::chat_start,
            assistant::llm_complete,
            cache::cache_get,
            cache::cache_merge,
            inbox::inbox_read,
            sessions::session_read,
            sessions::session_stamp,
            sessions::session_resume,
            sessions::vscode_open,
            sessions::take_pending_url,
            inbox::inbox_clear,
            inbox::notify_settings_set,
            notices::notice_popup,
            assistant::chat_cancel,
            assistant::tts,
            assistant::tts_voices,
            assistant::hook_status,
            assistant::stt,
            roles::roles_get,
            roles::roles_save,
            roles::roles_open,
            roles::ollama_loaded,
            roles::ollama_unload,
            chats::chats_list,
            chats::chats_archived,
            chat_search::chat_search,
            chat_search::chat_search_said,
            chat_search::chat_search_duet,
            chat_search::codex_app_chats,
            duet_log::duet_log_get,
            duet_log::duet_log_put,
            chats::chats_default_model,
            chat_thumbs::chat_thumbs_get,
            chat_thumbs::chat_thumb_set,
            chat_thumbs::chat_thumb_move,
            pictures::pictures_list,
            pictures::picture_add,
            pictures::picture_recrop,
            pictures::picture_rename,
            pictures::picture_remove,
            pictures::picture_give,
            chat_projects::chat_projects_get,
            chat_projects::chat_project_set,
            chat_projects::chat_projects_list,
            usage::claude_usage_machines,
            usage::claude_usage_limits,
            usage::claude_usage_limits_saved,
            attach::image_read,
            chat_colors::chat_colors_get,
            chat_colors::chat_color_set,
            chat_colors::chat_colors_import,
            chat_names::chat_names_get,
            chat_names::chat_name_set,
            chats::chats_stop,
            accounts::assistant_login,
            accounts::codex_connected,
            chats::codex_chat::codex_profile_address,
            codex_meter::codex_usage,
            chats::codex_chat_effort,
            chats::links::continue_chat,
            chats::links::personal_chats,
            chats::links::new_claude_chat,
            chats::links::ask_chat,
            chats::codex_chat_new,
            chats::codex_chats_list,
            chats::codex_session_read,
            chats::codex_timeline,
            chats::codex_session_stamp,
            chats::codex_chat_send,
            chats::codex_chat_stop,
            chats::chats_new,
            planning::chat_plan,
            planning::stop_plan,
            dots::dot_open,
            dot_mail::dot_mail,
            chats::chats_send,
            attach::clipboard_grab,
            attach::attach_save,
            chats::chats_open_external,
            chats::chats_done,
            wipe::chats_done_wipe,
            close_review::codex_close_plan,
            close_review::codex_close_apply,
            wipe::chats_past,
            wipe::chats_wipe_plan,
            wipe::chats_wipe_archived,
            chats::chat_mode_get,
            chats::chat_mode_set,
            chats::chat_folder_get,
            chats::chat_folder_set,
            local_files::local_paths_info,
            local_files::reveal_local,
            update::update_check,
            update::update_install,
            update::update_status,
            update::update_restart,
            update::update_restart_cancel,
            chats::codex_working,
            chats::codex_ask_get,
            chats::codex_ask_set,
            codex_ask::codex_asks,
            codex_ask::codex_ask_answer,
            chat_requests::chat_requests,
            sound_picker::picker_folders,
            sound_picker::picker_set_folders,
            sound_picker::picker_search,
            sound_picker::picker_read,
            sound_picker::picker_online,
            sound_picker::picker_import,
            chat_requests::chat_request_answer,
            closeout::chats_procs,
            closeout::chats_close,
            sessions::session_path,
            sessions::spoken_answer,
            phone::phone_status,
            phone::phone_start,
            phone::phone_stop,
            pty::pty_open,
            pty::pty_write,
            pty::pty_resize,
            pty::pty_close,
            usage::claude_usage,
            tokens::token_use,
            tokens::chat_context,
            remote::remote_status,
            remote::remote_set,
            remote::remote_pair,
            remote::remote_pair_cancel,
            remote::remote_revoke,
            remote::remote_view_only,
            remote::remote_away,
            remote::remote_away_reset,
            handoffs::handoffs_sources,
            handoffs::handoffs_set_sources,
            handoffs::handoffs_list,
            handoffs::handoffs_read,
            handoffs::handoffs_done,
            handoffs::handoffs_delete,
            gcal::gcal_status,
            gcal::gcal_client,
            gcal::gcal_connect,
            gcal::gcal_cancel,
            gcal::gcal_sync,
            gcal::gcal_set,
            gcal::gcal_disconnect,
            notes::notes_list,
            notes::notes_add,
            notes::notes_update,
            notes::notes_delete,
            tasks::tasks_list,
            tasks::tasks_add,
            tasks::tasks_update,
            tasks::tasks_done,
            tasks::tasks_note,
            tasks::tasks_drop,
            tasks::tasks_cli,
            chats::chat_tasks_get,
            chats::chat_tasks_set,
            chats::chat_duet_get,
            chats::chat_duet_set,
            panel::panel_settings_get,
            panel::panel_settings_set,
            panel::panel_sessions,
            panel::panel_close,
            panel::panel_send,
            voice::voice_settings_get,
            voice::voice_settings_set,
            voice::voice_keep_folder,
            voice::voice_mics,
            voice::voice_capture_button,
            voice::voice_learn_hotkey,
            voice::voice_learn_cancel,
            voice::voice_on_screen,
            voice::voice_call_on,
            voice::voice_forget_chat,
            voice::voice_kept,
            voice::voice_kept_bytes,
            voice::voice_kept_sound,
            voice::voice_kept_delete,
            voice::voice_kept_seen,
            voice::voice_kept_send,
            voice::voice_keep_text,
            crew_app::crew_status,
            crew_app::crew_enable,
            crew_app::crew_set_name,
            crew_app::crew_invite,
            crew_app::crew_cancel_invites,
            crew_app::crew_join,
            crew_app::crew_peers,
            crew_app::crew_confirm,
            crew_app::crew_remove,
            crew_app::crew_shares,
            crew_app::crew_share_chat,
            crew_app::crew_set_members,
            crew_app::crew_set_auto,
            crew_app::crew_unshare,
            crew_app::crew_suggestions,
            crew_app::crew_decide,
            crew_app::crew_remote_shares,
            crew_app::crew_remote_chat,
            crew_app::crew_remote_suggest,
            crew_app::crew_talk_read,
            crew_app::crew_talk_post,
            crew_app::crew_talk_picture,
            crew_app::crew_share_usage,
            crew_app::crew_friends_usage,
            crew_app::crew_codex_numbers,
            crew_app::crew_share_codex,
            crew_app::crew_share_repo,
            crew_app::crew_set_rule,
            crew_app::crew_proposals,
            crew_app::crew_propose_local,
            crew_app::crew_vote_local,
            crew_app::crew_merge_now,
            crew_app::crew_clones,
            crew_app::crew_repo_clone,
            crew_app::crew_repo_sync,
            crew_app::crew_repo_propose,
            crew_app::crew_remote_proposals,
            crew_app::crew_remote_proposal_fetch,
            crew_app::crew_remote_vote,
            crew_app::crew_branch_off,
            crew_app::crew_branches,
            crew_app::crew_folders,
            crew_app::crew_folder_home,
            crew_app::crew_folder_share,
            crew_app::crew_folder_members,
            crew_app::crew_folder_can_send,
            crew_app::crew_folder_unshare,
            crew_app::crew_folder_follow,
            crew_app::crew_folder_auto,
            crew_app::crew_folder_auto_send,
            crew_app::crew_folder_pause,
            crew_app::crew_folder_max,
            crew_app::crew_folder_unfollow,
            crew_app::crew_folder_sync,
            crew_app::crew_folder_pick,
            crew_app::crew_folder_add,
            crew_app::crew_assist_status,
            crew_app::crew_assist_allow,
            crew_app::crew_partner_settings,
            crew_app::crew_partner_allow,
            crew_app::crew_partner_cap,
            crew_app::crew_partner_links,
            crew_app::crew_partner_read,
            crew_app::crew_partner_join,
            crew_app::crew_partner_control,
            crew_app::crew_partner_intro,
            crew_app::crew_partner_held,
            crew_app::crew_partner_decide,
            crew_app::crew_assist_request,
            crew_app::crew_assist_answer,
            crew_app::crew_assist_ask,
            crew_app::crew_assist_view_only,
            crew_app::crew_assist_stop,
            crew_app::crew_assist_dismiss,
            crew_app::crew_assist_input,
            crew_app::crew_assist_screen,
            crew_app::crew_assist_frame,
            crew_app::crew_assist_log,
        ])
        .build(context())
        .expect("error while running Hangar")
        .run(|app, event| {
            match event {
                tauri::RunEvent::Exit => {
                    phone::shutdown(app);
                    remote::shutdown(app);
                    crew_app::shutdown(app);
                    chats::codex_chat::shutdown();
                }
                // Closing the main window quits Hangar. Hidden helper windows would otherwise keep
                // the old process alive, and the next launch would just hand over to it.
                tauri::RunEvent::WindowEvent { label, event: tauri::WindowEvent::Destroyed, .. } if label == "main" => {
                    app.exit(0);
                }
                _ => {}
            }
        });
}

/// The app's built-in configuration and files (also read by the command line for the app id).
fn context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}
