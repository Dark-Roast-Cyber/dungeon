//! OpenCode plugins that are npm packages: which ones the `plugins` list of an
//! OpenCode configuration names. That file can hold API keys, so nothing else in it
//! leaves this module, and an entry that is not a plain package name or a folder is
//! only described. Installing them is in `src/cli/lifecycle.rs`.

use crate::ui;
use serde_json::Value;

/// OpenCode reads both.
pub(crate) const CONFIGS: &[&str] = &["opencode.json", "opencode.jsonc"];
/// Plugins in one file. Far more than anyone uses, and it bounds comparing them.
const MAX_PLUGINS: usize = 100;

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
    /// Every package in the lists, and whether it is switched on after the last entry.
    pub(crate) named: Vec<(Package, bool)>,
    /// Those switched on.
    pub(crate) wanted: Vec<Package>,
    /// Those of them the dungeon has already, by name.
    pub(crate) present: Vec<String>,
    /// Entries that cannot be installed, with the reason.
    pub(crate) left_out: Vec<String>,
    /// What the list switches off: `ID`, `PREFIX.*` or `*`, or the position of an entry
    /// that is not safe to show. A plugin's code chooses its ID, so only a package that
    /// uses its own name can be recognised.
    pub(crate) off: Vec<String>,
}

impl Packages {
    pub(crate) fn is_empty(&self) -> bool {
        self.wanted.is_empty()
            && self.present.is_empty()
            && self.left_out.is_empty()
            && self.off.is_empty()
    }

    /// Add the plugins that the configuration file `file` with this `text` names. Like
    /// OpenCode, apply the entries in order: one starting with `-` switches off what is
    /// named before it, and naming it again switches it on.
    pub(crate) fn read(&mut self, file: &str, text: &str) {
        let entries = match plugins(text) {
            Ok(entries) => entries,
            Err(why) => {
                self.left_out.push(format!("plugins in {file} ({why})"));
                return;
            }
        };
        for (index, entry) in entries.iter().enumerate() {
            let text = specifier(entry);
            if let Some(id) = entry.as_str().and_then(|text| text.strip_prefix('-')) {
                if is_selector(id) {
                    self.switch(id, false);
                    self.off.retain(|off| off != id);
                    self.off.push(id.into());
                } else {
                    self.off.push(format!("entry {} in {file}", index + 1));
                }
            } else if text == "*" || text.ends_with(".*") || text.starts_with("opencode.") {
                // Switches on plugins named before it or built in: nothing more to install.
                self.switch(text, true);
                self.off.retain(|off| !selects(text, off));
            } else if is_package(text) {
                self.off.retain(|off| off != split(text).0);
                let options = !entry["options"].is_null();
                let name = split(text).0;
                match self.named.iter_mut().find(|(p, _)| p.name() == name) {
                    Some((known, on)) => {
                        known.options |= options;
                        *on = true;
                    }
                    None => {
                        let spec = text.into();
                        self.named.push((Package { spec, options }, true));
                    }
                }
            } else if ["/", "./", "../", "~/"].iter().any(|p| text.starts_with(p))
                && !text.contains("//")
                && !text.contains([':', '@'])
            {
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
        let on = self.named.iter().filter(|(_, on)| *on);
        self.wanted = on.map(|(package, _)| package.clone()).collect();
    }

    fn switch(&mut self, selector: &str, to: bool) {
        for (package, on) in &mut self.named {
            if selects(selector, package.name()) {
                *on = to;
            }
        }
    }

    /// Set aside the packages that `text`, the dungeon's own configuration, names in
    /// any version. False if that cannot be told.
    pub(crate) fn skip_present(&mut self, text: &str) -> bool {
        let Ok(entries) = plugins(text) else {
            return false;
        };
        let own: Vec<&str> = entries.iter().map(|e| split(specifier(e)).0).collect();
        self.wanted.retain(|package| {
            let present = own.contains(&package.name());
            if present {
                self.present.push(package.name().into());
            }
            !present
        });
        true
    }

    /// What is downloaded and what is not, before the user agrees.
    /// `files` says that plugin files are in the dungeon's copy of the settings.
    pub(crate) fn review(&self, running: bool, opencode: bool, files: bool) {
        if self.is_empty() {
            return;
        }
        ui::section("Plugins in your OpenCode settings");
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
            ("Switched off on this computer:", &self.off),
        ] {
            if !list.is_empty() {
                eprintln!("{title}\n{}", ui::clean_lines(list));
            }
        }
        if files && !self.off.is_empty() {
            ui::warn(
                "Files in plugins/ are copied even if they belong to a plugin that is switched off\n\
                 here. They will run in the dungeon.",
            );
        }
        eprintln!();
        if !self.wanted.is_empty() {
            if !running {
                eprintln!(
                    "This starts the dungeon, and adds OpenCode to its agents if it is missing. Plugins\n\
                     it already has are skipped."
                );
            } else if !opencode {
                eprintln!(
                    "This also adds OpenCode to the dungeon's agents, because it is missing."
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

/// The `plugins` list of a configuration, or why it cannot be used. The reason never
/// quotes the file.
fn plugins(text: &str) -> Result<Vec<Value>, &'static str> {
    let mut config: Value = plain_json(text)
        .and_then(|text| serde_json::from_str(&text).ok())
        .ok_or("the file is not valid JSON")?;
    match config.get_mut("plugins").map(Value::take) {
        Some(Value::Array(entries)) if entries.len() > MAX_PLUGINS => Err("more than 100 entries"),
        Some(Value::Array(entries)) => Ok(entries),
        _ => Ok(vec![]),
    }
}

/// What an entry of the list loads: a string, or an object's `package`.
fn specifier(entry: &Value) -> &str {
    let text = entry.as_str().or(entry["package"].as_str());
    text.unwrap_or("").trim()
}

/// Whether `selector` covers the plugin `id`, as OpenCode compares them.
fn selects(selector: &str, id: &str) -> bool {
    match selector.strip_suffix('*') {
        Some(prefix) => id.starts_with(prefix),
        None => selector == id,
    }
}

/// `*`, `PREFIX.*` or an ID in the characters of a package name, so it can be shown.
fn is_selector(text: &str) -> bool {
    text == "*" || (text.len() <= 256 && is_name(text.strip_suffix(".*").unwrap_or(text)))
}

/// A package specifier as (name, version). A scope starts with `@` too.
fn split(spec: &str) -> (&str, Option<&str>) {
    match spec.char_indices().skip(1).find(|(_, c)| *c == '@') {
        Some((at, _)) => (&spec[..at], Some(&spec[at + 1..])),
        None => (spec, None),
    }
}

fn word(text: &str, more: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || more.contains(c))
}

/// `NAME` or `@SCOPE/NAME` in the characters that npm allows.
fn is_name(text: &str) -> bool {
    let part = |text: &str| word(text, "._-") && !text.contains(|c: char| c.is_ascii_uppercase());
    match text.strip_prefix('@') {
        Some(scoped) => scoped
            .split_once('/')
            .is_some_and(|(scope, name)| part(scope) && part(name)),
        None => part(text),
    }
}

/// Whether this is a name on the npm registry with at most a version or tag. npm
/// also takes paths, addresses and aliases, which these characters cannot form, and
/// archive files, which it recognises by how they end.
fn is_package(spec: &str) -> bool {
    let (name, version) = split(spec);
    let archive = |text: &str| {
        let text = text.to_ascii_lowercase();
        [".tgz", ".tar", ".tar.gz"]
            .iter()
            .any(|end| text.ends_with(end))
    };
    let versioned = version.is_none_or(|version| {
        !archive(version)
            && match version.strip_prefix(['^', '~']) {
                Some(range) => {
                    range.starts_with(|c: char| c.is_ascii_digit()) && word(range, "._-")
                }
                None => word(version, "._-"),
            }
    });
    is_name(name) && !archive(name) && versioned && spec.len() <= 256
}

/// JSON with comments and trailing commas, as plain JSON. `None` if a comment does
/// not end.
fn plain_json(text: &str) -> Option<String> {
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
                loop {
                    let c = chars.next()?;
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
    Some(out)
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
                "@scope/name@latest", "plain", "tilde@^1.2.3-rc.1",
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
                "tilde@^1.2.3-rc.1",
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

        // The dungeon's own list may use versions that are not accepted from here.
        assert!(found.skip_present(
            r#"{"plugins":["@scope/name@>=1.0.0 <2",{"package":"plain@npm:x@1"},]}"#
        ));
        assert_eq!(found.present, ["@scope/name", "plain"]);
        assert!(!specs(&found).contains(&"@scope/name@latest"));
    }

    #[test]
    fn anything_but_a_registry_name_is_left_out_and_addresses_are_not_repeated() {
        for hostile in [
            "",
            "--registry=evil",
            "-git+https://TOKEN@example.invalid/x",
            "-a@TOKEN",
            "-a b",
            "-",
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
            "demo.tgz",
            "demo.tar",
            "demo.tar.gz",
            "@scope/demo.tgz",
            "a@demo.tgz",
            "a@demo.TGZ",
            "a@Demo.Tar",
            "a@demo.tar.gz",
            "@scope/a@demo.tgz",
            "a@^beta",
            "a@~beta",
            "a@^1.0.tgz",
            "@scope/a@^beta",
            "a@beta+1",
            "//user:TOKEN@example.invalid/p",
            "./https://user:TOKEN@example.invalid/x",
            "//example/TOKEN",
            "/https:/TOKEN",
            "../user@TOKEN",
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
            let shown = [found.left_out, found.off].concat();
            assert_eq!(shown.len(), 1, "{hostile:?}");
            let shown = &shown[0];
            assert!(shown.starts_with("entry 2 in opencode.json"), "{shown}");
            assert!(!shown.contains("TOKEN"), "{shown}");
        }
        for path in ["/home/me/plugin", "./plugin", "../plugin", "~/plugin"] {
            let found = read(&serde_json::json!({ "plugins": [{ "package": path }] }).to_string());
            assert!(found.wanted.is_empty());
            assert!(found.left_out[0].starts_with(path));
        }
    }

    #[test]
    fn a_leading_dash_switches_off_what_is_named_before_it() {
        for (list, wanted, off) in [
            (r#"["a","b@2","-b"]"#, &["a"][..], &["b"][..]),
            (r#"["-b","b@2"]"#, &["b@2"], &[]),
            (r#"["b","-b","b"]"#, &["b"], &[]),
            (r#"["a","-*","b"]"#, &["b"], &["*"]),
            (r#"["acme.x","acme","-acme.*"]"#, &["acme"], &["acme.*"]),
            (r#"["@s/a","-@s/a","-other"]"#, &[], &["@s/a", "other"]),
            // A name that npm would take for an archive can still be a plugin's ID.
            (r#"["acme.tar.plugin","-acme.tar.*"]"#, &[], &["acme.tar.*"]),
            (r#"["a","-*","-b","*"]"#, &["a"], &[]),
            // Names for plugins that OpenCode has, not for packages.
            (
                r#"["*","-opencode.provider.*","opencode.provider.openai"]"#,
                &[],
                &["opencode.provider.*"],
            ),
        ] {
            let found = read(&format!(r#"{{"plugins":{list}}}"#));
            assert_eq!(specs(&found), wanted, "{list}");
            assert_eq!(found.off, off, "{list}");
            assert!(found.left_out.is_empty(), "{list}");
        }
        // The second file goes on where the first one ended.
        let mut found = read(r#"{"plugins":["a","-b"]}"#);
        found.read("opencode.jsonc", r#"{"plugins":["-a","b"]}"#);
        assert_eq!(specs(&found), ["b"]);
        assert_eq!(found.off, ["a"]);
        let mut found = read(r#"{"plugins":["acme.x@1","b","-acme.*","-b"]}"#);
        found.read("opencode.jsonc", r#"{"plugins":["acme.*"]}"#);
        assert_eq!(specs(&found), ["acme.x@1"]);
        assert_eq!(found.off, ["b"]);
        // Only a string can switch off, and what cannot be shown is not.
        let found = read(r#"{"plugins":["a",{"package":"-a"},"-SECRET"]}"#);
        assert_eq!(specs(&found), ["a"]);
        assert_eq!(
            found.left_out,
            ["entry 2 in opencode.json (not an npm package name)"]
        );
        assert_eq!(found.off, ["entry 3 in opencode.json"]);
    }

    #[test]
    fn a_list_that_is_too_long_is_refused_on_both_sides() {
        let list = |n: usize| {
            let names: Vec<String> = (0..n).map(|i| format!("p{i}")).collect();
            serde_json::json!({ "plugins": names }).to_string()
        };
        assert_eq!(read(&list(MAX_PLUGINS)).wanted.len(), MAX_PLUGINS);
        let mut found = read(&list(MAX_PLUGINS + 1));
        assert!(found.wanted.is_empty());
        assert_eq!(
            found.left_out,
            ["plugins in opencode.json (more than 100 entries)"]
        );
        assert!(!found.skip_present(&list(MAX_PLUGINS + 1)));
    }

    #[test]
    fn a_file_that_is_not_json_is_named_but_not_quoted() {
        let unfinished = read(r#"{"plugins":["a"]} /* SECRET"#);
        assert!(unfinished.wanted.is_empty());
        assert!(unfinished.left_out[0].ends_with("(the file is not valid JSON)"));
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
