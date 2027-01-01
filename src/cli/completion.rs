//! Shell completion for commands, dungeon names and folders.

use super::*;

pub(super) use crate::windows::COMPLETE;

pub(super) fn completion(shell: &str) -> Result<i32> {
    let shells = clap_complete::env::Shells::builtins();
    let shell = shells
        .completer(shell)
        .ok_or_else(|| Error::new(format!("no completion for {shell:?}")))?;
    let mut script = Vec::new();
    shell.write_registration(COMPLETE, "dungeon", "dungeon", "dungeon", &mut script)?;
    print!("{}", String::from_utf8_lossy(&script));
    Ok(0)
}

/// Where the user's shell looks for completions, and what goes there. Each asks
/// `dungeon` for the script, so an updated Dungeon needs no new setup.
struct Setup {
    shell: &'static str,
    file: PathBuf,
    text: &'static str,
    /// The file is the user's own startup file, so text is added at its end.
    startup: bool,
}

const ZSH: &str = "\
# Tab completion for dungeon
if (( $+commands[dungeon] )); then
  (( $+functions[compdef] )) || { autoload -Uz compinit && compinit }
  source <(dungeon completion zsh)
fi
";

fn setup() -> Result<Setup> {
    if crate::windows::home().is_some() {
        return Err(Error::new(
            "on Windows, `dungeon completion install` shows how to set up tab completion",
        ));
    }
    let shell = std::env::var("SHELL").unwrap_or_default();
    let dir = |name: &str, default: &str| match std::env::var_os(name).map(PathBuf::from) {
        Some(path) if path.is_absolute() => Ok(path),
        _ => Ok::<_, Error>(crate::paths::home()?.join(default)),
    };
    Ok(match shell.rsplit('/').next().unwrap_or_default() {
        "bash" => Setup {
            shell: "bash",
            file: dir("XDG_DATA_HOME", ".local/share")?.join("bash-completion/completions/dungeon"),
            text: "source <(dungeon completion bash)\n",
            startup: false,
        },
        "fish" => Setup {
            shell: "fish",
            file: crate::paths::config_home()?.join("fish/completions/dungeon.fish"),
            text: "dungeon completion fish | source\n",
            startup: false,
        },
        "zsh" => Setup {
            shell: "zsh",
            file: dir("ZDOTDIR", "")?.join(".zshrc"),
            text: ZSH,
            startup: true,
        },
        _ => {
            return Err(Error::new(
                "tab completion works in bash, zsh and fish, and your login shell is none of these. If you use one of them anyway, `dungeon completion SHELL` prints its script",
            ));
        }
    })
}

impl Setup {
    /// The file as it is now; empty when there is none.
    fn current(&self) -> Result<String> {
        match std::fs::read(&self.file) {
            Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(e) => Err(Error::new(format!(
                "{}: {e}",
                crate::paths::tilde(&self.file)
            ))),
        }
    }

    fn installed(&self, current: &str) -> bool {
        let call = format!("dungeon completion {}", self.shell);
        current
            .lines()
            .any(|line| !line.trim_start().starts_with('#') && line.contains(&call))
    }
}

/// True when the user's shell could complete `dungeon` but is not set up to.
pub(super) fn completion_missing() -> bool {
    setup().is_ok_and(|setup| {
        setup
            .current()
            .is_ok_and(|current| !setup.installed(&current))
    })
}

pub(super) fn install_completion(yes: bool) -> Result<i32> {
    use std::io::Write;
    if crate::windows::home().is_some() {
        // Only PowerShell knows where its startup file is.
        eprintln!("Run these in PowerShell. They add tab completion to its startup file:\n");
        println!("if (!(Test-Path $PROFILE)) {{ New-Item -Force $PROFILE | Out-Null }}");
        println!(
            "Add-Content $PROFILE \"`ndungeon completion powershell | Out-String | Invoke-Expression\""
        );
        ui::say(
            "\nThen open a new terminal. If PowerShell says that running scripts is disabled, allow\nyour own with `Set-ExecutionPolicy -Scope CurrentUser RemoteSigned`.",
        );
        return Ok(0);
    }
    let setup = setup()?;
    let (shell, file) = (setup.shell, crate::paths::tilde(&setup.file));
    let current = setup.current()?;
    if setup.installed(&current) {
        ui::ok(&format!(
            "Tab completion is already set up for {shell}, in {file}."
        ));
        return Ok(0);
    }
    if !setup.startup && !current.is_empty() {
        return Err(Error::new(format!(
            "{file} already exists and is not from Dungeon. Move it away, then run this again"
        )));
    }
    eprintln!(
        "This {} {file}:\n",
        if setup.startup {
            "adds these lines to the end of"
        } else {
            "creates"
        }
    );
    for line in setup.text.lines() {
        eprintln!("  {line}");
    }
    eprintln!();
    if !yes && !import::confirm("Type y to set up tab completion: ")? {
        return Err(Error::new("cancelled; nothing changed"));
    }
    if let Some(dir) = setup.file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // Appending keeps the file's permissions and follows a link to dotfiles.
    let gap = match current.as_str() {
        "" => "",
        text if text.ends_with('\n') => "\n",
        _ => "\n\n",
    };
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(&setup.file)?
        .write_all(format!("{gap}{}", setup.text).as_bytes())?;
    ui::ok(&format!(
        "Set up tab completion for {shell}. Open a new terminal, type `dungeon ` and press Tab."
    ));
    if shell == "bash" {
        ui::note("this needs the bash-completion package, which most systems already have.");
    }
    Ok(0)
}

pub(super) fn dungeon_names() -> Vec<CompletionCandidate> {
    let names = crate::env::list().unwrap_or_default();
    names.into_iter().map(CompletionCandidate::new).collect()
}

pub(super) fn setting_keys() -> Vec<CompletionCandidate> {
    let settings = settings::SETTINGS.iter();
    settings
        .map(|s| CompletionCandidate::new(s.key).help(Some(s.title.into())))
        .collect()
}

/// Projects of the dungeon the typed line selects.
pub(super) fn projects_here(copies: bool) -> Vec<crate::env::Project> {
    // The shell passes the words typed so far as this process's arguments.
    let words: Vec<String> = std::env::args().collect();
    let typed = words
        .windows(2)
        .find(|pair| ["-d", "-e", "--dungeon", "--env"].contains(&pair[0].as_str()))
        .map(|pair| pair[1].clone());
    let env = typed
        .map_or_else(|| Ok(implicit_name(&Settings::load()?, None)), Ok)
        .and_then(|name| Env::load(&name));
    let projects = env.map(|env| env.config.projects).unwrap_or_default();
    projects
        .into_iter()
        .filter(|p| (p.mode == Mode::Copy) == copies)
        .collect()
}

pub(super) fn shared_folders() -> Vec<CompletionCandidate> {
    projects_here(false)
        .into_iter()
        .map(|p| match crate::windows::paths::from_linux(&p.path) {
            Some(windows) => CompletionCandidate::new(windows),
            None => CompletionCandidate::new(p.path),
        })
        .collect()
}

pub(super) fn copies() -> Vec<CompletionCandidate> {
    projects_here(true)
        .into_iter()
        .map(|p| CompletionCandidate::new(p.name))
        .collect()
}
