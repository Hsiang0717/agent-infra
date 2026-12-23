mod clipboard;
mod relay;
mod session;
mod storage;
mod transcript;

use std::io::{self, Read};

fn print_help() {
    println!(
        r#"agy-handoff: Antigravity Session Handoff & Clipboard Tool

USAGE:
    agy-handoff [OPTIONS]

MODES:
    (default)               Extract the latest assistant response from current session
                            and copy directly to the system clipboard.

    --set <TEXT>, -c <TEXT> Write the provided text directly to the clipboard.
                            (Used by /handoff dynamic agent summary)

    --stdin                 Read text from standard input and write to clipboard.
                            Example: cat memo.md | agy-handoff --stdin

    --last, --restore       Restore the latest saved handoff file back to the clipboard.

OPTIONS:
    --save                  Also persist the handoff text to ~/.gemini/antigravity-cli/handoffs/
                            (only applies to --stdin and --set; manual default mode never writes files).
    --project <NAME>        Optional project label used in the saved filename (defaults to CWD name).
    --relay                 Create a new conversation seeded with the handoff text via ConversationService.
                            (Works with --stdin, --set, and --last/--restore; clipboard & --save run first.)
    --open                  Implies --relay, and when running inside Herdr (HC_TERMINAL_SOCKET set),
                            spawns an independent visible `agy --conversation <id>` terminal.
    --model <MODEL>         Optional model slug or display name for --relay (defaults to "gemini-helium-high";
                            display names like "Gemini Neon (High)" are normalized to API slugs automatically).
    --title <TEXT>          Optional title for --relay (defaults to the handoff's first H1 heading).
    --project-id <ID>       Optional projectId override for --relay (defaults to current conversation's project).
    --session, -s <ID>      Specify an explicit session ID instead of auto-locating.
    --print, -p             Print the content to stdout in addition to clipboard.
    --help, -h              Show this help message.
"#
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();

    let mut explicit_session: Option<String> = None;
    let mut explicit_text: Option<String> = None;
    let mut explicit_project: Option<String> = None;
    let mut read_stdin = false;
    let mut save_to_disk = false;
    let mut restore_last = false;
    let mut do_relay = false;
    let mut relay_opts = relay::RelayOptions::default();
    let mut print_stdout = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => {
                print_help();
                return;
            }
            "--session" | "-s" => {
                if i + 1 < args.len() {
                    explicit_session = Some(args[i + 1].clone());
                    i += 1;
                } else {
                    eprintln!("Error: --session requires a session UUID argument.");
                    std::process::exit(1);
                }
            }
            "--set" | "-c" => {
                if i + 1 < args.len() {
                    explicit_text = Some(args[i + 1].clone());
                    i += 1;
                } else {
                    eprintln!("Error: --set requires a text argument.");
                    std::process::exit(1);
                }
            }
            "--project" => {
                if i + 1 < args.len() {
                    explicit_project = Some(args[i + 1].clone());
                    i += 1;
                } else {
                    eprintln!("Error: --project requires a name argument.");
                    std::process::exit(1);
                }
            }
            "--model" => {
                if i + 1 < args.len() {
                    relay_opts.model = Some(args[i + 1].clone());
                    i += 1;
                } else {
                    eprintln!("Error: --model requires a model alias or ID argument.");
                    std::process::exit(1);
                }
            }
            "--title" => {
                if i + 1 < args.len() {
                    relay_opts.title = Some(args[i + 1].clone());
                    i += 1;
                } else {
                    eprintln!("Error: --title requires a title argument.");
                    std::process::exit(1);
                }
            }
            "--project-id" => {
                if i + 1 < args.len() {
                    relay_opts.project_id = Some(args[i + 1].clone());
                    i += 1;
                } else {
                    eprintln!("Error: --project-id requires a project ID argument.");
                    std::process::exit(1);
                }
            }
            "--stdin" => {
                read_stdin = true;
            }
            "--save" => {
                save_to_disk = true;
            }
            "--relay" => {
                do_relay = true;
            }
            "--open" => {
                do_relay = true;
                relay_opts.open_terminal = true;
            }
            "--last" | "--restore" => {
                restore_last = true;
            }
            "--print" | "-p" => {
                print_stdout = true;
            }
            unknown => {
                eprintln!("Unknown argument: {}", unknown);
                print_help();
                std::process::exit(1);
            }
        }
        i += 1;
    }

    // Branch 0: Restore latest saved handoff to clipboard (and optionally relay)
    if restore_last {
        let app_data_dir = session::get_app_data_dir();
        let (path, content) = match storage::load_latest_handoff(&app_data_dir) {
            Ok(res) => res,
            Err(e) => {
                eprintln!("Error: {}", e);
                std::process::exit(1);
            }
        };

        if let Err(e) = clipboard::copy_to_clipboard(&content) {
            eprintln!("Error copying to clipboard: {}", e);
            std::process::exit(1);
        }

        if print_stdout {
            print!("{}", content);
        }

        println!(
            "✓ [agy-handoff] Restored latest handoff to clipboard ({} chars)\n  Source: {}",
            content.chars().count(),
            path.display()
        );
        if do_relay {
            run_relay_or_exit(&content, &relay_opts);
        }
        return;
    }

    // Branch 1: Stdin input
    if read_stdin {
        let mut buffer = String::new();
        if let Err(e) = io::stdin().read_to_string(&mut buffer) {
            eprintln!("Error reading stdin: {}", e);
            std::process::exit(1);
        }

        let saved = if save_to_disk {
            let app_data_dir = session::get_app_data_dir();
            let project = explicit_project.or_else(storage::infer_project_name_from_cwd);
            match storage::save_handoff(&app_data_dir, &buffer, project.as_deref()) {
                Ok(s) => Some(s),
                Err(e) => {
                    eprintln!("Error saving handoff file: {}", e);
                    std::process::exit(1);
                }
            }
        } else {
            None
        };

        if let Err(e) = clipboard::copy_to_clipboard(&buffer) {
            eprintln!("Error copying to clipboard: {}", e);
            if let Some(ref s) = saved {
                eprintln!("  Saved copy is still available at: {}", s.archive_path.display());
            }
            std::process::exit(1);
        }

        if print_stdout {
            print!("{}", buffer);
        }

        println!(
            "✓ [agy-handoff] Copied stdin text to clipboard ({} chars)",
            buffer.chars().count()
        );
        if let Some(s) = saved {
            println!("  Saved:  {}", s.archive_path.display());
            println!("  Latest: {}", s.latest_path.display());
        }
        if do_relay {
            run_relay_or_exit(&buffer, &relay_opts);
        }
        return;
    }

    // Branch 2: Explicit text provided via --set
    if let Some(text) = explicit_text {
        let saved = if save_to_disk {
            let app_data_dir = session::get_app_data_dir();
            let project = explicit_project.or_else(storage::infer_project_name_from_cwd);
            match storage::save_handoff(&app_data_dir, &text, project.as_deref()) {
                Ok(s) => Some(s),
                Err(e) => {
                    eprintln!("Error saving handoff file: {}", e);
                    std::process::exit(1);
                }
            }
        } else {
            None
        };

        if let Err(e) = clipboard::copy_to_clipboard(&text) {
            eprintln!("Error copying to clipboard: {}", e);
            if let Some(ref s) = saved {
                eprintln!("  Saved copy is still available at: {}", s.archive_path.display());
            }
            std::process::exit(1);
        }

        if print_stdout {
            print!("{}", text);
        }

        println!(
            "✓ [agy-handoff] Copied provided text to clipboard ({} chars)",
            text.chars().count()
        );
        if let Some(s) = saved {
            println!("  Saved:  {}", s.archive_path.display());
            println!("  Latest: {}", s.latest_path.display());
        }
        if do_relay {
            run_relay_or_exit(&text, &relay_opts);
        }
        return;
    }

    // Branch 3: Extract from session transcript (Default Mode)
    let session_res = match session::resolve_session_id(explicit_session) {
        Ok(res) => res,
        Err(err) => {
            eprintln!("Error resolving session ID: {}", err);
            std::process::exit(1);
        }
    };

    let extracted = match transcript::get_last_planner_response(
        &session_res.app_data_dir,
        &session_res.session_id,
    ) {
        Ok(ext) => ext,
        Err(err) => {
            eprintln!("Error reading transcript: {}", err);
            std::process::exit(1);
        }
    };

    if let Err(e) = clipboard::copy_to_clipboard(&extracted.content) {
        eprintln!("Error writing to clipboard: {}", e);
        std::process::exit(1);
    }

    if print_stdout {
        print!("{}", extracted.content);
    }

    println!(
        "✓ [agy-handoff] Copied raw response to clipboard!\n  Session: {} ({})\n  Step: #{} | Size: {} chars",
        session_res.session_id,
        session_res.source,
        extracted.step_index,
        extracted.content.chars().count()
    );
    if do_relay {
        run_relay_or_exit(&extracted.content, &relay_opts);
    }
}

fn run_relay_or_exit(content: &str, opts: &relay::RelayOptions) {
    let cfg = match relay::load_config_from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Error: {}", e);
            std::process::exit(1);
        }
    };

    match relay::relay_handoff(content, opts, &cfg) {
        Ok(res) => {
            println!("✓ [agy-handoff] Relayed to new conversation: {}", res.conversation_id);
            println!("  Title:   {}", res.title);
            println!("  Model:   {}", res.model);
            if let Some(ref pid) = res.project_id {
                println!("  Project: {}", pid);
            }
            println!("  Resume:  {}", res.resume_command);
            if let Some(ref term) = res.opened_terminal {
                println!("  Herdr:   opened terminal '{}'", term);
            } else if opts.open_terminal && !cfg.has_herdr {
                println!("  Herdr:   not detected (HC_TERMINAL_SOCKET unset); use the Resume command above.");
            }
        }
        Err(e) => {
            eprintln!(
                "Error relaying handoff (clipboard & any saved copy remain intact): {}",
                e
            );
            std::process::exit(1);
        }
    }
}
