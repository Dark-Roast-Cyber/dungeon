// Prints the licenses of everything linked into the desktop app, for its archives.
//   third-party.mjs RUST_TARGET
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { basename, dirname, extname, join } from "node:path";
import { fileURLToPath } from "node:url";

const manifest = fileURLToPath(new URL("../gui/Cargo.toml", import.meta.url));
const { packages, resolve } = JSON.parse(execFileSync("cargo", [
  "metadata", "--locked", "--format-version", "1",
  "--filter-platform", process.argv[2], "--manifest-path", manifest,
], { encoding: "utf8", maxBuffer: 1 << 30, cwd: dirname(manifest) }));

// What only builds or tests the app is not in it.
const nodes = new Map(resolve.nodes.map((node) => [node.id, node]));
const linked = new Set([resolve.root]);
for (const id of linked) {
  for (const { pkg, dep_kinds } of nodes.get(id).deps) {
    if (dep_kinds.some(({ kind }) => kind === null)) linked.add(pkg);
  }
}
linked.delete(resolve.root);

const named = /licen[cs]e|copying|copyright|notice|^ofl/i;
const code = new Set([".rs", ".py", ".toml", ".json", ".yaml", ".yml", ".html", ".svg", ".sh"]);
const texts = (folder, recursive) => readdirSync(folder, { recursive })
  .filter((name) => named.test(basename(name)) && !code.has(extname(name).toLowerCase()))
  .map((name) => join(folder, name))
  .filter((path) => statSync(path).isFile());

const list = [];
const users = new Map();
for (const { name, version, license, repository, authors, source, manifest_path } of packages
  .filter(({ id }) => linked.has(id))
  .sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0))) {
  const folder = dirname(manifest_path);
  const files = texts(folder, true);
  if (source?.startsWith("git+")) {
    // These keep their license at the top of the repository.
    let top = folder;
    while (!existsSync(join(top, ".cargo-ok")) && !existsSync(join(top, ".git"))) {
      if (dirname(top) === top) throw new Error(`${name}: no repository above ${folder}`);
      top = dirname(top);
    }
    if (top !== folder) files.push(...texts(top, false));
  }
  const label = `${name} ${version}`;
  const missing = files.length ? "" : `  (no license text in the package; authors: ${authors.join(", ") || "not named"})`;
  list.push(`${label}  ${license ?? "see its text"}  ${repository ?? ""}`.trimEnd() + missing);
  for (const file of files.sort()) {
    const text = readFileSync(file, "utf8").replaceAll("\r\n", "\n").trim();
    users.set(text, (users.get(text) ?? new Set()).add(label));
  }
}

const rule = "=".repeat(78);
const parts = ["Software from others in the Dungeon desktop app. Dungeon itself is under Apache-2.0 (LICENSE).", "", ...list];
for (const [text, labels] of users) parts.push("", rule, [...labels].join(", "), rule, "", text);
process.stdout.write(`${parts.join("\n")}\n`);
