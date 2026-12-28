import { readFileSync } from "node:fs";

const read = (path) => readFileSync(path, "utf8");
const packageVersion = JSON.parse(read("package.json")).version;
const dependencies = JSON.parse(read("package.json")).dependencies;
const rustPackages = new Map(
  Array.from(
    read("src-tauri/Cargo.lock").matchAll(
      /\[\[package\]\]\r?\nname = "([^"]+)"\r?\nversion = "([^"]+)"/g,
    ),
    (match) => [match[1], match[2]],
  ),
);
for (const [name, version] of Object.entries(dependencies)) {
  if (!name.startsWith("@tauri-apps/plugin-")) continue;
  const crate = name.replace("@tauri-apps/", "tauri-");
  const rustVersion = rustPackages.get(crate);
  if (
    !rustVersion ||
    version.split(".").slice(0, 2).join(".") !==
      rustVersion.split(".").slice(0, 2).join(".")
  ) {
    console.error(
      `Tauri plugin version drift: ${name} ${version}, ${crate} ${rustVersion}`,
    );
    process.exit(1);
  }
}
const versions = [
  packageVersion,
  JSON.parse(read("src-tauri/tauri.conf.json")).version,
  /^version\s*=\s*"([^"]+)"/m.exec(read("src-tauri/Cargo.toml"))?.[1],
  /^version\s*=\s*"([^"]+)"/m.exec(
    read("crates/agentterm-core/Cargo.toml"),
  )?.[1],
  /^version\s*=\s*"([^"]+)"/m.exec(read("crates/agenttermd/Cargo.toml"))?.[1],
  /name = "agentterm"\r?\nversion = "([^"]+)"/.exec(
    read("src-tauri/Cargo.lock"),
  )?.[1],
  /name = "agentterm"\r?\nversion = "([^"]+)"/.exec(read("Cargo.lock"))?.[1],
  /name = "agentterm-core"\r?\nversion = "([^"]+)"/.exec(
    read("Cargo.lock"),
  )?.[1],
  /name = "agenttermd"\r?\nversion = "([^"]+)"/.exec(read("Cargo.lock"))?.[1],
  /name = "agentterm-tui"\r?\nversion = "([^"]+)"/.exec(
    read("Cargo.lock"),
  )?.[1],
  JSON.parse(read("npm/agentterm/package.json")).version,
  /^version\s*=\s*"([^"]+)"/m.exec(read("agentterm-tui/Cargo.toml"))?.[1],
  /name = "agentterm-tui"\r?\nversion = "([^"]+)"/.exec(
    read("agentterm-tui/Cargo.lock"),
  )?.[1],
];
if (versions.some((version) => version !== packageVersion)) {
  console.error(`Version drift: ${versions.join(", ")}`);
  process.exit(1);
}

for (const workflow of [
  ".github/workflows/quality.yml",
  ".github/workflows/packages.yml",
]) {
  for (const line of read(workflow).split(/\r?\n/)) {
    const match = /^\s*(?:-\s*)?uses:\s*([^#\s]+)/.exec(line);
    if (!match) continue;
    const reference = match[1];
    if (!/@[0-9a-f]{40}$/i.test(reference)) {
      console.error(
        `${workflow}: action is not pinned to a commit: ${reference}`,
      );
      process.exit(1);
    }
  }
}

const npm = JSON.parse(read("npm/agentterm/package.json"));
if (
  JSON.stringify(npm.os) !== JSON.stringify(["win32"]) ||
  JSON.stringify(npm.cpu) !== JSON.stringify(["x64"])
) {
  console.error("npm package must explicitly target win32 x64");
  process.exit(1);
}

// The launcher path and the npm packager's staged vendor name must agree,
// otherwise a package built from a renamed executable cannot start.
const launcher = read("npm/agentterm/bin/agentterm.js");
const packager = read("scripts/package-npm.mjs");
const launcherName = /join\(root,\s*"vendor",\s*"([^"]+)"\)/.exec(
  launcher,
)?.[1];
const stagedName = /join\(packageDir,\s*"vendor",\s*"([^"]+)"\)/.exec(
  packager,
)?.[1];
if (!launcherName || !stagedName || launcherName !== stagedName) {
  console.error(
    `npm vendor name mismatch: launcher=${launcherName}, packager=${stagedName}`,
  );
  process.exit(1);
}

if (
  !packager.includes(
    'copyFileSync(daemon, join(packageDir, "vendor", "agenttermd.exe"))',
  )
) {
  console.error("npm packager must stage vendor/agenttermd.exe");
  process.exit(1);
}
if (!packager.includes('join(packageDir, "vendor", "mobile-assets")')) {
  console.error("npm packager must stage the matching mobile page assets");
  process.exit(1);
}
const packages = read(".github/workflows/packages.yml");
for (const required of [
  "workspaces: . -> target",
  "cargo build --release -p agenttermd --bin agenttermd",
  "- name: Build Windows desktop package",
  "if: runner.os == 'Windows'",
  'args: --bundles nsis --config "${{ runner.temp }}/agentterm-windows.json"',
  "Set-Content -LiteralPath (Join-Path $env:RUNNER_TEMP 'agentterm-windows.json')",
  '{"bundle":{"resources":{"../target/release/agenttermd.exe":"agenttermd.exe","../dist/":"mobile-assets/"}}}',
  "- name: Install Windows NSIS package into isolated runner directory",
  "- name: Verify installed Windows desktop startup, resources and cleanup",
  "- name: Verify installed Windows native project-file reference",
  "- name: Build macOS control-plane daemon",
  "cargo build --release -p agenttermd --bin agenttermd --target aarch64-apple-darwin",
  "cp target/aarch64-apple-darwin/release/agenttermd target/aarch64-apple-darwin/release/agenttermd-aarch64-apple-darwin",
  "- name: Build macOS desktop package",
  "if: runner.os == 'macOS'",
  "args: --target aarch64-apple-darwin --bundles dmg --config ${{ runner.temp }}/agentterm-macos.json",
  '{"bundle":{"externalBin":["../target/aarch64-apple-darwin/release/agenttermd"],"resources":{"../dist/":"mobile-assets/"}}}',
  '> "$RUNNER_TEMP/agentterm-macos.json"',
  "- name: Verify bundled macOS control-plane daemon",
  "images=(target/aarch64-apple-darwin/release/bundle/dmg/*.dmg)",
  'hdiutil attach -readonly -nobrowse -mountpoint "$mount_dir"',
  'daemon="$app/Contents/MacOS/agenttermd"',
  'test -f "$app/Contents/Resources/mobile-assets/index.html"',
  'lipo -archs "$binary" | grep -qw arm64',
  '"$daemon" --stop',
  "CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID)",
  "NSRunningApplication(processIdentifier: pid)",
  "Desktop process tree sample 1:",
  "Desktop process tree sample 2:",
  "Desktop data directory before launch (KiB):",
  "Desktop data directory after normal exit (KiB):",
  "guard instance.terminate()",
  '"$RUNNER_TEMP/agentterm-window" "$app/Contents/MacOS/$executable"',
  "No surviving bundled daemon after native desktop exit",
  "sessions::tests::macos_real_cli_pty_start_and_stop",
  "claude: real PTY startup",
  "codex: real PTY startup",
  'hdiutil detach "$mount_dir"',
  "target/release/agentterm.exe target/release/agenttermd.exe dist-npm",
  "cargo build --release -p agentterm-tui --bin agentterm",
  "path: target/release/",
]) {
  if (!packages.includes(required)) {
    console.error(`Package workflow is missing required fragment: ${required}`);
    process.exit(1);
  }
}

// Release assembly must be able to carry both platforms' artifacts.
const release = read("scripts/package-release.mjs");
for (const token of [
  "windows-x64-setup.exe",
  "macos-arm64.dmg",
  "macos-arm64-tui",
]) {
  if (!release.includes(token)) {
    console.error(`release assembly is missing asset pattern: ${token}`);
    process.exit(1);
  }
}
