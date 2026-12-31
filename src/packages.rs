//! OpenCode plugins that are npm packages: which ones the `plugins` list of an
//! OpenCode configuration names. That file can hold API keys, so nothing else in it
//! leaves this module, and an entry that is not a plain package name or a folder is
//! only described. Installing them is in `src/cli/lifecycle.rs`.

use crate::ui;
use serde_json::Value;

/// OpenCode reads both.
pub(crate) const CONFIGS: &[&str] = &["opencode.json", "opencode.jsonc"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Package {
    /// `NAME` or `NAME@VERSION`, safe as a command argument.
    pub(crate) spec: String,
    /// It has options in the configuration, which are never copied.
    pub(crate) options: bool,
}

impl Package {
    /// The name without its version.
    pub(crate) fn name(&self) -> &str {
        split(&self.spec).0
    }
}

#[derive(Debug, Default)]
pub(crate) struct Packages {
    pub(crate) wanted: Vec<Package>,
    /// Those of them the dungeon has already, by name.
    pub(crate) present: Vec<String>,
    /// Entries that cannot be installed, with the reason.
    pub(crate) left_out: Vec<String>,
}

impl Packages {
    pub(crate) fn is_empty(&self) -> bool {
        self.wanted.is_empty() && self.present.is_empty() && self.left_out.is_empty()
    }

    /// Add the plugins that the configuration file `file` with this `text` names.
    pub(crate) fn read(&mut self, file: &str, text: &str) {
        let Ok(config) = serde_json::from_str::<Value>(&plain_json(text)) else {
            // The error could quote the file.
            self.left_out
                .push(format!("plugins in {file} (the file is not valid JSON)"));
            return;
        };
        let entries = config["plugins"].as_array().map_or(&[][..], Vec::as_slice);
        for (index, entry) in entries.iter().enumerate() {
            let text = entry.as_str().or(entry["package"].as_str()).unwrap_or("");
            if is_package(text) {
                let options = !entry["options"].is_null();
                let name = split(text).0;
                match self.wanted.iter_mut().find(|p| p.name() == name) {
                    Some(known) => known.options |= options,
                    None => self.wanted.push(Package {
                        spec: text.into(),
                        options,
                    }),
                }
            } else if ["/", "./", "../", "~/"].iter().any(|p| text.starts_with(p)) {
                self.left_out
                    .push(format!("{text} (a folder or file on this computer)"));
            } else {
                // Not shown: an address can hold a password or token in any part.
                let kind = if text.contains("://") || text.starts_with("git") {
                    "a Git or web address"
                } else {
                    "not an npm package name"
                };
                self.left_out
                    .push(format!("entry {} in {file} ({kind})", index + 1));
            }
        }
    }

    /// Set aside the packages that `text`, the dungeon's own configuration, names.
    pub(crate) fn skip_present(&mut self, text: &str) {
        let mut own = Packages::default();
        own.read("", text);
        self.wanted.retain(|package| {
            let present = own.wanted.iter().any(|o| o.name() == package.name());
            if present {
                self.present.push(package.name().into());
            }
            !present
        });
    }

    /// What is downloaded and what is not, before the user agrees.
    pub(crate) fn review(&self, starts: bool) {
        if self.is_empty() {
            return;
        }
        ui::section("OpenCode plugins from npm");
        if !self.wanted.is_empty() {
            eprintln!("Downloaded from npm and run in the dungeon:");
        }
        for package in &self.wanted {
            let note = if package.options {
                ui::dim("  without its options, which can hold keys")
            } else {
                String::new()
            };
            eprintln!("  {}{note}", package.spec);
        }
        for (title, list) in [
            ("Already in the dungeon:", &self.present),
            ("Left out:", &self.left_out),
        ] {
            if !list.is_empty() {
                eprintln!("{title}\n{}", ui::clean_lines(list));
            }
        }
        eprintln!();
        if !self.wanted.is_empty() {
            if starts {
                eprintln!(
                    "This starts the dungeon, and installs OpenCode there if it is missing. Plugins it\n\
                     already has are skipped."
                );
            }
            eprintln!("If you change your list later, the dungeon keeps the plugins it has.");
            ui::warn(
                "Plugins can use the dungeon's logins and shared folders. Install only those you trust.",
            );
            eprintln!();
        }
    }
}

/// A package specifier as (name, version). A scope starts with `@` too.
fn split(spec: &str) -> (&str, Option<&str>) {
    match spec.char_indices().skip(1).find(|(_, c)| *c == '@') {
        Some((at, _)) => (&spec[..at], Some(&spec[at + 1..])),
        None => (spec, None),
    }
}

/// Whether this is a name on the npm registry with at most a version or tag. npm
/// also takes paths, addresses and aliases, which these characters cannot form.
fn is_package(spec: &str) -> bool {
    let word = |text: &str, more: &str| {
        text.starts_with(|c: char| c.is_ascii_alphanumeric())
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || more.contains(c))
    };
    let (name, version) = split(spec);
    let part = |text: &str| word(text, "._-") && !text.contains(|c: char| c.is_ascii_uppercase());
    let named = match name.strip_prefix('@') {
        Some(scoped) => scoped
            .split_once('/')
            .is_some_and(|(scope, name)| part(scope) && part(name)),
        None => part(name),
    };
    let versioned = version
        .is_none_or(|version| word(version.strip_prefix(['^', '~']).unwrap_or(version), "._-+"));
    named && versioned && spec.len() <= 256
}

/// JSON with comments and trailing commas, as plain JSON.
fn plain_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push(c);
                while let Some(c) = chars.next() {
                    out.push(c);
                    match c {
                        '\\' => out.extend(chars.next()),
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '/' if chars.peek() == Some(&'/') => while chars.next_if(|c| *c != '\n').is_some() {},
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
                out.push(' ');
            }
            ']' | '}' => {
                let end = out.trim_end().len();
                if out[..end].ends_with(',') {
                    out.truncate(end - 1);
                }
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Packages {
        let mut packages = Packages::default();
        packages.read("opencode.json", text);
        packages
    }

    fn specs(packages: &Packages) -> Vec<&str> {
        packages.wanted.iter().map(|p| p.spec.as_str()).collect()
    }

    #[test]
    fn names_come_from_strings_and_objects_also_with_comments() {
        let mut found = read(
            r#"{ // "plugins": ["commented"]
              "provider": {"url": "https://example.invalid/*x*/", "key": "a\",]"},
              /* "plugins": ["commented"], **/
              "plugins": [
                "@scope/name@latest", "plain", "tilde@^1.2.3-rc.1+b",
                {"package": "with-options", "options": {"apiKey": "SECRET"}},
                {"package": "without"}, // last
              ],
            }"#,
        );
        assert_eq!(
            specs(&found),
            [
                "@scope/name@latest",
                "plain",
                "tilde@^1.2.3-rc.1+b",
                "with-options",
                "without"
            ]
        );
        let options: Vec<bool> = found.wanted.iter().map(|p| p.options).collect();
        assert_eq!(options, [false, false, false, true, false]);
        assert!(found.left_out.is_empty());
        assert!(!format!("{found:?}").contains("SECRET"));

        // The other file names one again: once is enough, whatever its version.
        found.read("opencode.jsonc", r#"{"plugins":["plain@2","more"]}"#);
        assert_eq!(specs(&found)[1..].len(), 5);
        assert!(!specs(&found).contains(&"plain@2"));

        found.skip_present(r#"{"plugins":["@scope/name@1.0.0",{"package":"plain"},]}"#);
        assert_eq!(found.present, ["@scope/name", "plain"]);
        assert!(!specs(&found).contains(&"@scope/name@latest"));
    }

    #[test]
    fn anything_but_a_registry_name_is_left_out_and_addresses_are_not_repeated() {
        for hostile in [
            "",
            "-g",
            "--registry=evil",
            "@-scope/x",
            "@scope/-x",
            "@scope",
            "@scope/a/b",
            "a b",
            "a;touch x",
            "$(id)",
            "`id`",
            "a|b",
            "a\nb",
            "a\u{1b}[2Jb",
            "a@",
            "a@-1",
            "a@1 || 2",
            "a@npm:TOKEN",
            "a@https://TOKEN@example.invalid/x",
            "TOKEN@github.com:a/b",
            "user/TOKEN",
            "github:user/TOKEN",
            "git+https://user:TOKEN@example.invalid/a.git",
            "https://user:TO/KEN@example.invalid/a.tgz?token=TOKEN",
            "file:../TOKEN",
            "..",
            "ünicode",
        ] {
            let text = serde_json::json!({ "plugins": ["ok", hostile] }).to_string();
            let found = read(&text);
            assert_eq!(specs(&found), ["ok"], "{hostile:?}");
            assert_eq!(found.left_out.len(), 1, "{hostile:?}");
            let shown = &found.left_out[0];
            assert!(shown.starts_with("entry 2 in opencode.json ("), "{shown}");
            assert!(!shown.contains("TOKEN"), "{shown}");
        }
        for path in ["/home/me/plugin", "./plugin", "../plugin", "~/plugin"] {
            let found = read(&serde_json::json!({ "plugins": [{ "package": path }] }).to_string());
            assert!(found.wanted.is_empty());
            assert!(found.left_out[0].starts_with(path));
        }
    }

    #[test]
    fn a_file_that_is_not_json_is_named_but_not_quoted() {
        let found = read(r#"{"key": SECRET"#);
        assert_eq!(
            found.left_out,
            ["plugins in opencode.json (the file is not valid JSON)"]
        );
        for other in ["[]", "{}", r#"{"plugins":"x"}"#, r#"{"plugins":{}}"#] {
            let found = read(other);
            assert!(found.wanted.is_empty() && found.left_out.is_empty());
        }
    }
}
