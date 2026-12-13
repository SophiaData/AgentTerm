// Drive the debug AgentTerm window through WebDriver.
// Records each UI action. Does not treat a missing control as success.
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import path from "node:path";

const artifactBody = "这条交付只属于当前任务\n";
const artifactLabel = "界面核对记录";
const revisedGoal = "修订后的目标只留在这项任务";
const revisedScope = "修订范围不派发";
const artifactSha = createHash("sha256").update(artifactBody).digest("hex");
const artifactBytes = Buffer.byteLength(artifactBody);

const exe = path.resolve("src-tauri/target/debug/agentterm.exe");
const driverBin = process.env.TAURI_DRIVER || "tauri-driver";
const root = path.join(
  process.env.RUNNER_TEMP || process.env.TEMP || ".",
  "agentterm-gui-drive",
);
fs.mkdirSync(path.join(root, "webview"), { recursive: true });
fs.mkdirSync(path.join(root, "localappdata"), { recursive: true });
fs.mkdirSync(path.join(root, "appdata"), { recursive: true });

const fixtureDir = path.resolve("scripts/ci-fixture-cli");
const env = {
  ...process.env,
  LOCALAPPDATA: path.join(root, "localappdata"),
  APPDATA: path.join(root, "appdata"),
  WEBVIEW2_USER_DATA_FOLDER: path.join(root, "webview"),
  // The relay child inherits this. Reviewer reports come back as fail.
  // That is a fixture send-back, not a model decision and not a passing gate.
  AGENTTERM_FIXTURE_MODE: "reject",
};
if (process.platform === "win32") {
  const currentPath = env.Path || env.PATH || "";
  const withFixture = `${fixtureDir}${path.delimiter}${currentPath}`;
  env.Path = withFixture;
  env.PATH = withFixture;
}

const steps = [];
function record(name, result, detail = "") {
  const line = `GUI_STEP name=${name} result=${result}${detail ? ` detail=${detail}` : ""}`;
  steps.push({ name, result, detail });
  console.log(line);
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function recordedDurations(events) {
  return (events || [])
    .filter(
      (event) =>
        Number.isInteger(event?.startedAtMs) &&
        Number.isInteger(event?.finishedAtMs) &&
        event.startedAtMs > 0 &&
        event.finishedAtMs >= event.startedAtMs,
    )
    .map((event) => event.finishedAtMs - event.startedAtMs);
}

function durationsForNode(nodeName) {
  const files = [
    ...persistedTaskFiles(path.join(root, "localappdata")),
    ...persistedTaskFiles(path.join(root, "appdata")),
    ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Local"),
    ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Roaming"),
  ];
  const durations = [];
  for (const { document } of latestTaskDocuments(files)) {
    const node = document?.workflow?.nodes?.find(
      (item) => item.name === nodeName,
    );
    if (!node) continue;
    const events = (document.events || []).filter(
      (event) => event.stepId === node.id,
    );
    for (const event of events) {
      if (event.state === "running") continue;
      const started = events.find(
        (item) =>
          item.attemptId === event.attemptId &&
          item.state === "running" &&
          item.id !== event.id,
      );
      const start = event.startedAtMs ?? started?.startedAtMs;
      const finish = event.finishedAtMs;
      if (
        Number.isInteger(start) &&
        Number.isInteger(finish) &&
        start > 0 &&
        finish >= start
      ) {
        durations.push(finish - start);
      }
    }
  }
  return durations;
}

function fixtureNotModelKept(text) {
  const fixture = text.includes("ci-fixture-cli");
  const label = text.includes("这次启动的是检查夹具，不是模型成功。");
  if (text.includes("模型已成功")) return false;
  if (fixture) return label;
  return !label;
}

function timingTextKept(text, durations) {
  if (!text.includes("没有工具级步骤")) return false;
  if (text.includes("工具步骤：") || text.includes("费用：")) return false;
  const shown = text.match(/已记录耗时 (\d+) 毫秒/);
  if (shown) return durations.includes(Number(shown[1]));
  if (durations.length > 0) return false;
  return text.includes("这次记录没有工具级步骤、耗时或费用");
}

function latestTaskDocuments(files) {
  const documents = [];
  for (const file of files) {
    if (
      !file.name.startsWith("agentterm-task-") ||
      file.name.endsWith(".lock")
    ) {
      continue;
    }
    const lines = file.text.split("\n").filter((line) => line.startsWith("{"));
    for (let index = lines.length - 1; index >= 0; index -= 1) {
      try {
        const document = JSON.parse(lines[index]).document;
        if (document) documents.push({ name: file.name, document });
        break;
      } catch {
        // A torn tail is ignored; the previous complete line is used.
      }
    }
  }
  return documents;
}

function findNamedFile(dir, fileName, depth = 0) {
  if (!dir || depth > 6) return null;
  let entries = [];
  try {
    entries = fs.readdirSync(dir, { withFileTypes: true });
  } catch {
    return null;
  }
  for (const entry of entries) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      const found = findNamedFile(full, fileName, depth + 1);
      if (found) return found;
    } else if (entry.name === fileName) {
      return full;
    }
  }
  return null;
}

function persistedTaskFiles(dir) {
  const found = [];
  const walk = (current, depth) => {
    if (depth > 6) return;
    let entries = [];
    try {
      entries = fs.readdirSync(current, { withFileTypes: true });
    } catch {
      return;
    }
    for (const entry of entries) {
      const full = path.join(current, entry.name);
      if (entry.isDirectory()) walk(full, depth + 1);
      else if (/^agentterm-(main-task-ledger|task-)/.test(entry.name)) {
        try {
          found.push({ name: entry.name, text: fs.readFileSync(full, "utf8") });
        } catch {
          found.push({ name: entry.name, text: "" });
        }
      }
    }
  };
  walk(dir, 0);
  return found;
}

async function wd(method, pathname, body) {
  const response = await fetch(`http://127.0.0.1:4444${pathname}`, {
    method,
    headers: body ? { "content-type": "application/json" } : undefined,
    body: body ? JSON.stringify(body) : undefined,
  });
  const text = await response.text();
  let json = null;
  try {
    json = text ? JSON.parse(text) : null;
  } catch {
    json = { raw: text };
  }
  return { status: response.status, json, text };
}

async function waitForDriver() {
  const deadline = Date.now() + 30000;
  while (Date.now() < deadline) {
    try {
      const status = await wd("GET", "/status");
      if (status.status === 200) return;
    } catch {
      // driver still starting
    }
    await sleep(500);
  }
  throw new Error("tauri-driver did not open port 4444");
}

function elementId(found) {
  if (found.status !== 200) return null;
  const value = found.json?.value;
  if (!value || typeof value !== "object" || Array.isArray(value)) return null;
  const id =
    value["element-6066-11e4-a52e-4f735466cecf"] || value.ELEMENT || null;
  return typeof id === "string" && id.length > 0 ? id : null;
}

async function find(session, using, value) {
  const found = await wd("POST", `/session/${session}/element`, {
    using,
    value,
  });
  return { status: found.status, id: elementId(found), body: found.text };
}

async function click(session, id) {
  return wd(
    "POST",
    `/session/${session}/element/${encodeURIComponent(id)}/click`,
    {},
  );
}

async function typeInto(session, id, text) {
  return wd(
    "POST",
    `/session/${session}/element/${encodeURIComponent(id)}/value`,
    { text },
  );
}

async function isEnabled(session, id) {
  const found = await wd(
    "GET",
    `/session/${session}/element/${encodeURIComponent(id)}/enabled`,
  );
  return found.json?.value === true;
}

async function clickButton(session, xpath) {
  const deadline = Date.now() + 15000;
  let last = null;
  while (Date.now() < deadline) {
    const found = await find(session, "xpath", xpath);
    if (found.id && (await isEnabled(session, found.id))) {
      const pointer = await click(session, found.id);
      if (pointer.status === 200) {
        return { status: 200, how: "pointer", body: pointer.text || "" };
      }
      const script = await wd("POST", `/session/${session}/execute/sync`, {
        script: "arguments[0].click(); return true;",
        args: [{ "element-6066-11e4-a52e-4f735466cecf": found.id }],
      });
      return {
        status: script.status,
        how: "script",
        body: `pointer=${pointer.status} ${(pointer.text || "").slice(0, 240)} script=${(script.text || "").slice(0, 180)}`,
      };
    }
    last = found;
    await sleep(500);
  }
  return {
    status: last?.status ?? 0,
    how: "not-enabled",
    body: (last?.body || "").slice(0, 240),
  };
}

async function pageText(session) {
  const source = await wd("GET", `/session/${session}/source`);
  return source.text || "";
}

function stopProcess(child) {
  if (!child?.pid) return;
  if (process.platform === "win32") {
    spawnSync("taskkill", ["/T", "/F", "/PID", String(child.pid)], {
      stdio: "ignore",
    });
    return;
  }
  child.kill();
}

// Debug cargo builds do not enable tauri's custom-protocol feature, so the
// window loads devUrl (http://localhost:1420) instead of the embedded files.
const vite = spawn(
  process.platform === "win32" ? "pnpm.cmd" : "pnpm",
  ["exec", "vite", "--host", "localhost", "--port", "1420", "--strictPort"],
  {
    env,
    cwd: process.cwd(),
    stdio: ["ignore", "pipe", "pipe"],
    shell: process.platform === "win32",
  },
);
let viteLog = "";
vite.stdout?.on("data", (chunk) => {
  viteLog += chunk.toString();
});
vite.stderr?.on("data", (chunk) => {
  viteLog += chunk.toString();
});
vite.on("error", (error) => {
  viteLog += `spawn error: ${error.message}\n`;
});

async function waitForFrontend() {
  const deadline = Date.now() + 40000;
  let last = "not-requested";
  while (Date.now() < deadline) {
    try {
      const response = await fetch("http://localhost:1420/");
      const text = await response.text();
      if (response.status === 200 && text.includes('id="root"')) return;
      last = `http=${response.status}`;
    } catch (error) {
      last = error instanceof Error ? error.message : String(error);
    }
    await sleep(500);
  }
  throw new Error(`vite did not serve http://localhost:1420 (${last})`);
}

const driver = spawn(driverBin, [], {
  env,
  stdio: ["ignore", "pipe", "pipe"],
});
let driverLog = "";
driver.stdout.on("data", (chunk) => {
  driverLog += chunk.toString();
});
driver.stderr.on("data", (chunk) => {
  driverLog += chunk.toString();
});
driver.on("error", (error) => {
  driverLog += `spawn error: ${error.message}\n`;
});

let session = null;
let exitCode = 1;
try {
  if (!fs.existsSync(exe)) throw new Error(`missing ${exe}`);
  const fixtureExe = path.join(fixtureDir, "claude.exe");
  if (process.platform === "win32") {
    const compiled = spawnSync(
      "rustc",
      [path.join(fixtureDir, "main.rs"), "-o", fixtureExe],
      { encoding: "utf8" },
    );
    if (compiled.status !== 0 || !fs.existsSync(fixtureExe)) {
      record(
        "fixture-cli",
        "compile-failed",
        `${compiled.stderr || compiled.stdout || ""}`.slice(0, 400),
      );
      throw new Error("fixture claude.exe was not compiled");
    }
    record(
      "fixture-cli",
      "exe-on-path",
      "claude.exe is a fixture. Reviewer reports are rewritten to fail. This is not Claude Code and is not a model success.",
    );
  } else {
    record(
      "fixture-cli",
      "skipped",
      "windows fixture exe is compiled on the runner",
    );
  }
  await waitForFrontend();
  record(
    "frontend",
    "dev-server",
    "debug build loads http://localhost:1420; vite is serving the repository frontend",
  );
  await waitForDriver();
  const created = await wd("POST", "/session", {
    capabilities: {
      alwaysMatch: {
        browserName: "wry",
        "tauri:options": { application: exe },
      },
    },
  });
  session = created.json?.value?.sessionId || created.json?.sessionId;
  if (!session) {
    record("session", "failed", JSON.stringify(created.json).slice(0, 500));
    throw new Error("webdriver session was not created");
  }
  record("session", "opened", session);
  await wd("POST", `/session/${session}/timeouts`, { implicit: 1000 });

  let consoleButton = null;
  const consoleDeadline = Date.now() + 30000;
  while (Date.now() < consoleDeadline) {
    consoleButton = await find(
      session,
      "xpath",
      "//button[normalize-space()='打开任务控制台']",
    );
    if (consoleButton.id) break;
    await sleep(1000);
  }
  if (!consoleButton?.id) {
    const title = await wd("GET", `/session/${session}/title`);
    const source = await wd("GET", `/session/${session}/source`);
    const visible = (source.text || "")
      .replace(/<[^>]+>/g, " ")
      .replace(/\s+/g, " ")
      .slice(0, 400);
    record(
      "window",
      "missing-console-button",
      `title=${JSON.stringify(title.json?.value ?? title.text).slice(0, 120)} text=${visible}`,
    );
    throw new Error("AgentTerm window did not expose 打开任务控制台");
  }
  record("window", "visible");

  const editorQuery = "//*[@aria-label='Bot 节点属性']";
  const editorBefore = await find(session, "xpath", editorQuery);
  const worker = await find(
    session,
    "xpath",
    "//button[.//strong[normalize-space()='执行 Bot']]",
  );
  if (!worker.id) {
    record(
      "click-node",
      "not-found",
      `editor-before=${Boolean(editorBefore.id)}`,
    );
  } else {
    const clicked = await click(session, worker.id);
    const editorAfter = await find(session, "xpath", editorQuery);
    const openedByClick =
      clicked.status === 200 && !editorBefore.id && Boolean(editorAfter.id);
    record(
      "click-node",
      openedByClick ? "selected-canvas-node" : "click-failed",
      `http=${clicked.status} editor-before=${Boolean(editorBefore.id)} editor-after=${Boolean(editorAfter.id)} body=${(clicked.text || "").slice(0, 180)}`,
    );
  }

  const opened = await click(session, consoleButton.id);
  record(
    "open-console",
    opened.status === 200 ? "clicked" : "click-failed",
    `http=${opened.status}`,
  );
  await sleep(1000);
  let source = await pageText(session);

  const enable = await find(
    session,
    "xpath",
    "//button[normalize-space()='启用任务记录']",
  );
  if (enable.id) {
    const enabled = await click(session, enable.id);
    record(
      "enable-ledger",
      enabled.status === 200 ? "clicked" : "click-failed",
      `http=${enabled.status}`,
    );
    await sleep(1000);
    source = await pageText(session);
  } else if (
    source.includes("安排下一项工作") ||
    source.includes("保存任务计划")
  ) {
    record("enable-ledger", "already-enabled");
  } else {
    record("enable-ledger", "not-found");
  }

  const projectDir = path.join(root, "project");
  fs.mkdirSync(projectDir, { recursive: true });
  let requested = { status: 0, how: "", body: "" };
  let dialog = null;
  let dialogText = "";
  for (let attempt = 0; attempt < 2; attempt += 1) {
    requested = await clickButton(
      session,
      "//button[normalize-space()='添加项目' and not(ancestor::*[@hidden])]",
    );
    if (requested.status !== 200) break;
    dialog = spawnSync(
      "powershell.exe",
      [
        "-NoProfile",
        "-File",
        path.join(process.cwd(), "scripts", "complete-folder-dialog.ps1"),
        projectDir,
      ],
      { encoding: "utf8", timeout: 70000 },
    );
    dialogText =
      `${dialog.stdout || ""}\n${dialog.stderr || ""}\nstatus=${dialog.status} error=${dialog.error ? dialog.error.message : ""} attempt=${attempt + 1}`
        .replace(/\s+/g, " ")
        .slice(-1200);
    if (dialog.status === 0) break;
    await sleep(800);
  }
  if (requested.status !== 200) {
    record(
      "add-project",
      "click-failed",
      `how=${requested.how} http=${requested.status} ${requested.body}`,
    );
    record("create-task", "blocked", "添加项目 was not clicked");
  } else if (!dialog || dialog.status !== 0) {
    const page = (await pageText(session))
      .replace(/<[^>]+>/g, " ")
      .replace(/\s+/g, " ");
    const notice = page.includes("无法添加项目")
      ? page.slice(
          page.indexOf("无法添加项目"),
          page.indexOf("无法添加项目") + 180,
        )
      : "";
    record(
      "add-project",
      "dialog-not-completed",
      `how=${requested.how} ${dialogText} ${notice}`,
    );
    record("create-task", "blocked", "native folder dialog was not completed");
  } else {
    record(
      "add-project",
      "dialog-completed",
      `how=${requested.how} ${dialogText}`,
    );
    await sleep(1500);
    const goal = await find(session, "xpath", "//textarea[@name='goal']");
    const scope = await find(session, "xpath", "//textarea[@name='scope']");
    if (!goal.id || !scope.id) {
      record(
        "create-task",
        "form-missing",
        `goal=${goal.status} scope=${scope.status}`,
      );
    } else {
      const goalTyped = await typeInto(
        session,
        goal.id,
        "核对界面是否能保存任务",
      );
      const scopeTyped = await typeInto(
        session,
        scope.id,
        "只读检查，不改用户文件",
      );
      const saved = await clickButton(
        session,
        "//button[normalize-space()='保存任务计划']",
      );
      await sleep(1500);
      const after = await pageText(session);
      const savedText = after.includes("任务计划已保存");
      record(
        "create-task",
        saved.status === 200 && savedText ? "saved" : "save-failed",
        `how=${saved.how} http=${saved.status} goal=${goalTyped.status} scope=${scopeTyped.status} notice=${savedText} ${saved.body}`,
      );
      await clickButton(
        session,
        "//button[contains(normalize-space(),'最近会话')]",
      );
      await sleep(400);
      await clickButton(
        session,
        "//button[contains(normalize-space(),'Bot 工作流')]",
      );
      await sleep(800);
      const added = await clickButton(
        session,
        "//button[normalize-space()='＋ 添加 Bot']",
      );
      record(
        "add-bot",
        added.status === 200 ? "clicked" : "click-failed",
        `http=${added.status} how=${added.how}`,
      );
      await sleep(500);
      const name = await find(
        session,
        "xpath",
        "//*[@aria-label='Bot 节点属性']//input",
      );
      if (!name.id) {
        record("rename-bot", "input-missing", `http=${name.status}`);
      } else {
        await wd(
          "POST",
          `/session/${session}/element/${encodeURIComponent(name.id)}/clear`,
          {},
        );
        const typed = await typeInto(session, name.id, "汇总 Bot");
        record(
          "rename-bot",
          typed.status === 200 ? "typed" : "type-failed",
          `http=${typed.status}`,
        );
      }
      const connected = await clickButton(
        session,
        "//button[normalize-space()='连接到选中节点']",
      );
      record(
        "connect-bot",
        connected.status === 200 ? "clicked" : "click-failed",
        `http=${connected.status} how=${connected.how}`,
      );
      const addedSide = await clickButton(
        session,
        "//button[normalize-space()='＋ 添加 Bot']",
      );
      await sleep(400);
      const sideName = await find(
        session,
        "xpath",
        "//*[@aria-label='Bot 节点属性']//input",
      );
      if (sideName.id) {
        await wd(
          "POST",
          `/session/${session}/element/${encodeURIComponent(sideName.id)}/clear`,
          {},
        );
        await typeInto(session, sideName.id, "旁路 Bot");
      }
      const sideConnected = await clickButton(
        session,
        "//button[normalize-space()='连接到选中节点']",
      );
      record(
        "add-side",
        addedSide.status === 200 && sideConnected.status === 200
          ? "connected"
          : "not-connected",
        `add=${addedSide.status} connect=${sideConnected.status}`,
      );
      const dragged = await wd("POST", `/session/${session}/execute/sync`, {
        script:
          "const canvas = document.querySelector('.bot-canvas-nodes'); const button = canvas ? [...canvas.querySelectorAll('button')].find((item) => item.innerText.includes('汇总 Bot')) : null; if (!button) return ''; const startX = 40; const startY = 36; const down = new PointerEvent('pointerdown', { bubbles: true, cancelable: true, button: 0, clientX: startX, clientY: startY, pointerId: 1 }); const move = new PointerEvent('pointermove', { bubbles: true, cancelable: true, button: 0, clientX: startX + 72, clientY: startY + 48, pointerId: 1 }); const up = new PointerEvent('pointerup', { bubbles: true, cancelable: true, button: 0, clientX: startX + 72, clientY: startY + 48, pointerId: 1 }); button.dispatchEvent(down); button.dispatchEvent(move); button.dispatchEvent(up); return 'sent';",
        args: [],
      });
      await sleep(400);
      const dragRead = await wd("POST", `/session/${session}/execute/sync`, {
        script:
          "const canvas = document.querySelector('.bot-canvas-nodes'); const button = canvas ? [...canvas.querySelectorAll('button')].find((item) => item.innerText.includes('汇总 Bot')) : null; if (!button) return ''; return button.style.left + ' ' + button.style.top;",
        args: [],
      });
      const dragStyle = String(dragRead.json?.value || "");
      const dragMoved = /^\d+px \d+px$/.test(dragStyle.trim());
      record(
        "drag-move",
        dragMoved ? "moved" : "not-moved",
        `http=${dragged.status} style=${dragStyle}`,
      );
      const squadName = "本机核对小队";
      const squadTyped = await wd("POST", `/session/${session}/execute/sync`, {
        script: `const el = document.querySelector('input[name="squad-name"]'); if (!el) return false; const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set; setter.call(el, ${JSON.stringify(squadName)}); el.dispatchEvent(new Event('input', { bubbles: true })); return true;`,
        args: [],
      });
      const squadClick = await clickButton(
        session,
        "//button[normalize-space()='收成小队']",
      );
      record(
        "squad-form",
        squadTyped.status === 200 && squadClick.status === 200
          ? "formed"
          : "not-formed",
        `http=${squadTyped.status}/${squadClick.status}`,
      );
      const workflow = await clickButton(
        session,
        "//button[normalize-space()='保存工作流']",
      );
      await sleep(1000);
      const workflowText = await wd(
        "POST",
        `/session/${session}/execute/sync`,
        {
          script:
            "const text = document.body ? document.body.innerText : ''; const alert = [...document.querySelectorAll('[role=alert]')].map((node) => node.innerText).join(' | '); return JSON.stringify({saved: text.includes('Bot 工作流已保存'), alert: alert.slice(0, 300), how: ''});",
          args: [],
        },
      );
      record(
        "save-workflow",
        workflow.status === 200 &&
          String(workflowText.json?.value || "").includes('"saved":true')
          ? "saved"
          : "not-saved",
        `click=${workflow.status} how=${workflow.how} detail=${String(workflowText.json?.value || "").slice(0, 300)}`,
      );
      await sleep(500);
      const dragKept = await wd("POST", `/session/${session}/execute/sync`, {
        script:
          "const canvas = document.querySelector('.bot-canvas-nodes'); const button = canvas ? [...canvas.querySelectorAll('button')].find((item) => item.innerText.includes('汇总 Bot')) : null; const gate = document.querySelector('[aria-label=\"证据闸门\"]'); return JSON.stringify({ style: button ? button.style.left + ' ' + button.style.top : '', gate: gate ? gate.innerText.replace(/\\s+/g, ' ') : '' });",
        args: [],
      });
      let dragAfter = { style: "", gate: "" };
      try {
        dragAfter = JSON.parse(String(dragKept.json?.value || "{}"));
      } catch {
        dragAfter = { style: "", gate: "" };
      }
      const dragReloaded =
        String(dragAfter.style || "").trim() === dragStyle.trim() &&
        dragMoved &&
        !String(dragAfter.gate || "").includes("证据已绑定");
      record(
        "drag-reload",
        dragReloaded ? "kept" : "missing",
        `style=${dragAfter.style} gate=${String(dragAfter.gate || "").slice(0, 160)}`,
      );
    }
  }

  const openedHome = await clickButton(
    session,
    "//button[contains(normalize-space(),'新建会话')]",
  );
  record(
    "open-home",
    openedHome.status === 200 ? "clicked" : "click-failed",
    `how=${openedHome.how} http=${openedHome.status} ${openedHome.body}`,
  );
  const shown = await wd("POST", `/session/${session}/execute/sync`, {
    script:
      "const button = document.querySelector('button.workspace-new-session'); if (button) button.click(); return document.body ? document.body.innerText.slice(0, 500) : '';",
    args: [],
  });
  const shownText = String(shown.json?.value || "").replace(/\s+/g, " ");
  record(
    "open-home-text",
    shown.status === 200 ? "read" : "failed",
    `http=${shown.status} ${shownText.slice(0, 300)}`,
  );
  if (
    shownText.includes(projectDir) ||
    shownText.toLowerCase().includes(projectDir.toLowerCase())
  ) {
    record("project-path", "prepared-folder", projectDir);
  } else if (shownText.includes("Documents")) {
    record(
      "project-path",
      "documents-not-prepared-folder",
      `prepared=${projectDir}`,
    );
  } else {
    record("project-path", "unseen", shownText.slice(0, 180));
  }
  await sleep(1500);
  source = `${shownText}\n${await pageText(session)}`;
  const claude = await find(
    session,
    "xpath",
    "//button[.//strong[normalize-space()='Claude Code']]",
  );
  let claudeEnabled = false;
  if (claude.id) {
    const enabled = await wd(
      "GET",
      `/session/${session}/element/${encodeURIComponent(claude.id)}/enabled`,
    );
    claudeEnabled = enabled.json?.value === true;
    record(
      "claude-tool",
      claudeEnabled ? "fixture-installed" : "not-installed",
      `http=${enabled.status} fixture claude.exe on PATH, not a Claude Code install`,
    );
  } else if (source.includes("尚未找到可用 CLI")) {
    record(
      "claude-tool",
      "not-installed",
      "尚未找到可用 CLI; fixture was not discovered",
    );
  } else {
    record("claude-tool", "not-shown", source.slice(0, 240));
  }

  if (claudeEnabled) {
    const picked = await clickButton(
      session,
      "//button[.//strong[normalize-space()='Claude Code']]",
    );
    const started = await clickButton(
      session,
      "//button[contains(normalize-space(),'打开 Claude Code 会话')]",
    );
    record(
      "start-session",
      started.status === 200 ? "fixture-clicked" : "click-failed",
      `pick=${picked.status} http=${started.status} fixture, not a real model`,
    );
    await sleep(4000);
    const startedText = await wd("POST", `/session/${session}/execute/sync`, {
      script:
        "return document.body ? document.body.innerText.slice(0, 800) : '';",
      args: [],
    });
    const startedVisible = String(startedText.json?.value || "").replace(
      /\s+/g,
      " ",
    );
    record(
      "session-text",
      startedVisible.includes("fixture-cli")
        ? "fixture-visible"
        : "no-fixture-text",
      startedVisible.slice(0, 300),
    );
    const panel = await clickButton(
      session,
      "//button[contains(@class,'im-inspector-trigger') and contains(normalize-space(),'任务')]",
    );
    record(
      "open-task-panel",
      panel.status === 200 ? "clicked" : "click-failed",
      `http=${panel.status}`,
    );
    await sleep(1000);
  } else if (
    steps.some(
      (step) => step.name === "claude-tool" && step.result === "not-installed",
    )
  ) {
    record(
      "start-session",
      "blocked",
      "fixture claude.exe was not accepted as an installed CLI; no session was started",
    );
  } else {
    record(
      "start-session",
      "not-reached",
      "the CLI picker was not opened, so no session was started",
    );
  }

  fs.writeFileSync(path.join(projectDir, "check.md"), artifactBody, "utf8");
  const artifactTyped = await wd("POST", `/session/${session}/execute/sync`, {
    script: `const pathInput = document.querySelector('input[name="path"]'); const labelInput = document.querySelector('input[name="label"]'); if (!pathInput || !labelInput) return false; const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set; setter.call(pathInput, 'check.md'); setter.call(labelInput, ${JSON.stringify(artifactLabel)}); pathInput.dispatchEvent(new Event('input', { bubbles: true })); labelInput.dispatchEvent(new Event('input', { bubbles: true })); return true;`,
    args: [],
  });
  const artifactClick = await clickButton(
    session,
    "//button[normalize-space()='保存文件版本']",
  );
  let artifactText = "";
  const artifactDeadline = Date.now() + 10000;
  while (Date.now() < artifactDeadline) {
    const read = await wd("POST", `/session/${session}/execute/sync`, {
      script:
        "const node = document.querySelector('[aria-labelledby=\"artifacts-title\"]'); return node ? node.innerText.replace(/\\s+/g, ' ') : '';",
      args: [],
    });
    artifactText = String(read.json?.value || "");
    if (
      artifactText.includes(artifactLabel) &&
      artifactText.includes("v1") &&
      artifactText.includes("check.md")
    ) {
      break;
    }
    await sleep(400);
  }
  const artifactSaved =
    artifactTyped.json?.value === true &&
    artifactClick.status === 200 &&
    artifactText.includes(artifactLabel) &&
    artifactText.includes("check.md");
  record(
    "artifact-save",
    artifactSaved ? "stored" : "missing",
    `http=${artifactTyped.status}/${artifactClick.status} ${artifactText.slice(0, 240)}`,
  );
  const artifactOpen = await clickButton(
    session,
    "//button[normalize-space()='查看内容']",
  );
  let artifactPreview = "";
  const previewDeadline = Date.now() + 10000;
  while (Date.now() < previewDeadline) {
    const read = await wd("POST", `/session/${session}/execute/sync`, {
      script:
        "const node = document.querySelector('[aria-label=\"文件内容\"]'); return node ? node.innerText.replace(/\\s+/g, ' ') : '';",
      args: [],
    });
    artifactPreview = String(read.json?.value || "");
    if (artifactPreview.includes("这条交付只属于当前任务")) break;
    await sleep(400);
  }
  const artifactOpened =
    artifactOpen.status === 200 &&
    artifactPreview.includes("这条交付只属于当前任务");
  record(
    "artifact-open",
    artifactOpened ? "opened" : "missing",
    `http=${artifactOpen.status} ${artifactPreview.slice(0, 240)}`,
  );

  const link = await clickButton(
    session,
    "//button[normalize-space()='关联当前会话']",
  );
  record(
    "link-session",
    link.status === 200 ? "clicked" : "not-clicked",
    `how=${link.how} http=${link.status} ${link.body}`,
  );
  await sleep(1000);

  const trigger = await clickButton(
    session,
    "//button[contains(normalize-space(),'开始受控执行')]",
  );
  record(
    "trigger",
    trigger.status === 200 ? "clicked" : "not-clicked",
    `how=${trigger.how} http=${trigger.status} ${trigger.body}`,
  );
  let executionResult = "not-observed";
  let executionText = "";
  const executionDeadline = Date.now() + 50000;
  while (Date.now() < executionDeadline) {
    const execution = await wd("POST", `/session/${session}/execute/sync`, {
      script:
        "const text = document.body ? document.body.innerText : ''; const at = text.indexOf('当前任务'); const card = at >= 0 ? text.slice(at, at + 900) : text.slice(-900); const marks = ['待核实','结果待核实','执行中','此步骤未通过','需要人工核实'].filter((item) => text.includes(item)); return marks.join(',') + ' || ' + card;",
      args: [],
    });
    executionText = String(execution.json?.value || "").replace(/\s+/g, " ");
    if (
      executionText.includes("待核实") ||
      executionText.includes("结果待核实")
    ) {
      executionResult = "recovery-required";
      break;
    }
    if (
      executionText.includes("此步骤未通过") ||
      executionText.includes("失败")
    ) {
      executionResult = "failed";
      break;
    }
    await sleep(3000);
  }
  if (executionResult === "not-observed") {
    executionResult = executionText.includes("执行中")
      ? "still-running"
      : "not-observed";
  }
  await clickButton(session, "//button[normalize-space()='刷新状态']");
  await sleep(1000);
  const refreshed = await wd("POST", `/session/${session}/execute/sync`, {
    script:
      "const text = document.body ? document.body.innerText : ''; const at = text.indexOf('当前任务'); const card = at >= 0 ? text.slice(at, at + 900) : ''; const marks = ['待核实','结果待核实','执行中','此步骤未通过','需要人工核实','尚未开始'].filter((item) => text.includes(item)); return marks.join(',') + ' || ' + card;",
    args: [],
  });
  executionText = String(refreshed.json?.value || executionText).replace(
    /\s+/g,
    " ",
  );
  if (
    executionText.includes("待核实") ||
    executionText.includes("结果待核实")
  ) {
    executionResult = "recovery-required";
  } else if (executionText.includes("此步骤未通过")) {
    executionResult = "failed";
  } else if (executionText.includes("尚未开始")) {
    executionResult = "not-started";
  }
  record("execution", executionResult, executionText.slice(0, 700));
  const openRun = await clickButton(
    session,
    "//button[normalize-space()='查看汇总 Bot的本次记录']",
  );
  await sleep(500);
  const runRecord = await wd("POST", `/session/${session}/execute/sync`, {
    script:
      "const region = document.querySelector('[aria-label=\"本次执行记录\"]'); return region ? region.innerText.replace(/\\s+/g, ' ') : '';",
    args: [],
  });
  const runRecordText = String(runRecord.json?.value || "");
  const runDurations = durationsForNode("汇总 Bot");
  const runOpened =
    openRun.status === 200 &&
    runRecordText.includes("汇总 Bot") &&
    runRecordText.includes("启动进程：") &&
    runRecordText.includes("claude.exe") &&
    /进程号 \d+/.test(runRecordText) &&
    runRecordText.includes("没有请求停止") &&
    runRecordText.includes("已确认退出") &&
    runRecordText.includes("原因：进程正常退出，工作流节点完成") &&
    timingTextKept(runRecordText, runDurations) &&
    fixtureNotModelKept(runRecordText);
  record(
    "run-record",
    runOpened ? "opened" : "not-opened",
    `http=${openRun.status} durations=${runDurations.join(",") || "none"} ${runRecordText.slice(0, 400)}`,
  );
  const backToTask = await clickButton(
    session,
    "//section[@aria-label='本次执行记录']//button[normalize-space()='返回任务']",
  );
  await sleep(500);
  const returned = await find(
    session,
    "xpath",
    "//button[normalize-space()='查看汇总 Bot的本次记录']",
  );
  record(
    "run-return",
    backToTask.status === 200 && returned.id ? "returned" : "not-returned",
    `http=${backToTask.status}`,
  );
  const search = await find(
    session,
    "xpath",
    "//label[contains(.,'搜索执行记录')]//input",
  );
  const typed = search.id
    ? await typeInto(session, search.id, "汇总 Bot")
    : { status: 0 };
  await sleep(300);
  const summaryVisible = await find(
    session,
    "xpath",
    "//button[normalize-space()='查看汇总 Bot的本次记录']",
  );
  const reviewerHidden = await find(
    session,
    "xpath",
    "//button[normalize-space()='查看审查 Bot的本次记录']",
  );
  const searchFiltered =
    typed.status === 200 && summaryVisible.id && !reviewerHidden.id;
  record(
    "run-search",
    searchFiltered ? "filtered" : "not-filtered",
    `http=${typed.status} summary=${Boolean(summaryVisible.id)} reviewer=${Boolean(reviewerHidden.id)}`,
  );
  const verdict = await wd("POST", `/session/${session}/execute/sync`, {
    script:
      "const gate = document.querySelector('[aria-label=\"证据闸门\"]'); const check = document.querySelector('[aria-label=\"核实任务状态\"]'); return JSON.stringify({ gate: gate ? gate.innerText.replace(/\\s+/g, ' ') : '', check: check ? check.innerText.replace(/\\s+/g, ' ') : '' });",
    args: [],
  });
  let verdictText = { gate: "", check: "" };
  try {
    verdictText = JSON.parse(String(verdict.json?.value || "{}"));
  } catch {
    verdictText = { gate: "", check: "" };
  }
  const cardReturned =
    String(verdictText.check || "").includes("验收未通过，已退回") &&
    String(verdictText.gate || "").includes("尚未生成证据闸门") &&
    !String(verdictText.gate || "").includes("证据已绑定");
  record(
    "send-back",
    cardReturned ? "returned" : "not-returned",
    `check=${String(verdictText.check || "").slice(0, 240)} gate=${String(verdictText.gate || "").slice(0, 240)}`,
  );
  const noteBody = "这条留言只属于当前任务";
  const boardNoteBody = "这条留言写在重新打开前的画布上";
  const boardReplyBody = "这条回复写在重新打开后的画布上";
  const noteTyped = await wd("POST", `/session/${session}/execute/sync`, {
    script: `const el = document.querySelector('textarea[name="note"]'); if (!el) return false; const setter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set; setter.call(el, ${JSON.stringify(noteBody)}); el.dispatchEvent(new Event('input', { bubbles: true })); return true;`,
    args: [],
  });
  const noteClick = await clickButton(
    session,
    "//button[normalize-space()='保存留言']",
  );
  const readNote = async () => {
    const read = await wd("POST", `/session/${session}/execute/sync`, {
      script:
        "const note = document.querySelector('[aria-label=\"本地留言\"]'); const gate = document.querySelector('[aria-label=\"证据闸门\"]'); return JSON.stringify({ note: note ? note.innerText.replace(/\\s+/g, ' ') : '', gate: gate ? gate.innerText.replace(/\\s+/g, ' ') : '' });",
      args: [],
    });
    try {
      return JSON.parse(String(read.json?.value || "{}"));
    } catch {
      return { note: "", gate: "" };
    }
  };
  let savedNote = { note: "", gate: "" };
  const noteDeadline = Date.now() + 10000;
  while (Date.now() < noteDeadline) {
    savedNote = await readNote();
    if (String(savedNote.note || "").includes(noteBody)) break;
    await sleep(400);
  }
  record(
    "note-save",
    noteClick.status === 200 && String(savedNote.note || "").includes(noteBody)
      ? "saved"
      : "not-saved",
    `http=${noteTyped.status}/${noteClick.status} ${String(savedNote.note || "").slice(0, 240)}`,
  );
  await clickButton(session, "//button[normalize-space()='刷新状态']");
  await sleep(1000);
  const reloadedNote = await readNote();
  const noteText = String(reloadedNote.note || "");
  const noteGateText = String(reloadedNote.gate || "");
  const noteKept =
    noteText.includes(noteBody) &&
    noteText.includes("note-1") &&
    noteGateText.includes("尚未生成证据闸门") &&
    !noteGateText.includes("证据已绑定");
  record("note-reload", noteKept ? "kept" : "missing", noteText.slice(0, 300));
  record(
    "note-gate",
    noteGateText.includes("证据已绑定")
      ? "bound"
      : noteGateText.includes("尚未生成证据闸门")
        ? "absent"
        : "unseen",
    noteGateText.slice(0, 240),
  );
  const replyBody = "这条回复挂在同一条留言下";
  const openReply = await clickButton(
    session,
    "//button[normalize-space()='回复note-1']",
  );
  const replyTyped = await wd("POST", `/session/${session}/execute/sync`, {
    script: `const el = document.querySelector('textarea[name="reply"]'); if (!el) return false; const setter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set; setter.call(el, ${JSON.stringify(replyBody)}); el.dispatchEvent(new Event('input', { bubbles: true })); return true;`,
    args: [],
  });
  const replyClick = await clickButton(
    session,
    "//button[normalize-space()='保存回复']",
  );
  let savedReply = { note: "", gate: "" };
  const replyDeadline = Date.now() + 10000;
  while (Date.now() < replyDeadline) {
    savedReply = await readNote();
    if (String(savedReply.note || "").includes(replyBody)) break;
    await sleep(400);
  }
  record(
    "reply-save",
    openReply.status === 200 &&
      replyClick.status === 200 &&
      String(savedReply.note || "").includes(replyBody)
      ? "saved"
      : "not-saved",
    `http=${openReply.status}/${replyTyped.status}/${replyClick.status} ${String(savedReply.note || "").slice(0, 240)}`,
  );
  await clickButton(session, "//button[normalize-space()='刷新状态']");
  await sleep(1000);
  const reloadedReply = await readNote();
  const replyText = String(reloadedReply.note || "");
  const replyGateText = String(reloadedReply.gate || "");
  const replyKept =
    replyText.includes(noteBody) &&
    replyText.includes(replyBody) &&
    replyText.includes("note-1-reply-1") &&
    replyGateText.includes("尚未生成证据闸门") &&
    !replyGateText.includes("证据已绑定");
  record(
    "reply-reload",
    replyKept ? "kept" : "missing",
    replyText.slice(0, 320),
  );
  record(
    "reply-gate",
    replyGateText.includes("证据已绑定")
      ? "bound"
      : replyGateText.includes("尚未生成证据闸门")
        ? "absent"
        : "unseen",
    replyGateText.slice(0, 240),
  );
  const watchClick = await clickButton(
    session,
    "//button[normalize-space()='留意这项任务']",
  );
  let watchText = "";
  const watchDeadline = Date.now() + 10000;
  while (Date.now() < watchDeadline) {
    const read = await wd("POST", `/session/${session}/execute/sync`, {
      script:
        "const watch = document.querySelector('[aria-label=\"任务留意\"]'); const gate = document.querySelector('[aria-label=\"证据闸门\"]'); return JSON.stringify({ watch: watch ? watch.innerText.replace(/\\s+/g, ' ') : '', gate: gate ? gate.innerText.replace(/\\s+/g, ' ') : '' });",
      args: [],
    });
    try {
      const parsed = JSON.parse(String(read.json?.value || "{}"));
      watchText = String(parsed.watch || "");
      if (watchText.includes("正在留意这项任务")) break;
    } catch {
      watchText = "";
    }
    await sleep(400);
  }
  await clickButton(session, "//button[normalize-space()='刷新状态']");
  await sleep(1000);
  const watchReload = await wd("POST", `/session/${session}/execute/sync`, {
    script:
      "const watch = document.querySelector('[aria-label=\"任务留意\"]'); const gate = document.querySelector('[aria-label=\"证据闸门\"]'); return JSON.stringify({ watch: watch ? watch.innerText.replace(/\\s+/g, ' ') : '', gate: gate ? gate.innerText.replace(/\\s+/g, ' ') : '' });",
    args: [],
  });
  let watchAfter = { watch: "", gate: "" };
  try {
    watchAfter = JSON.parse(String(watchReload.json?.value || "{}"));
  } catch {
    watchAfter = { watch: "", gate: "" };
  }
  const watchKept =
    watchClick.status === 200 &&
    String(watchAfter.watch || "").includes("正在留意这项任务") &&
    String(watchAfter.gate || "").includes("尚未生成证据闸门") &&
    !String(watchAfter.gate || "").includes("证据已绑定");
  record(
    "watch-reload",
    watchKept ? "kept" : "missing",
    `http=${watchClick.status} ${String(watchAfter.watch || "").slice(0, 240)} gate=${String(watchAfter.gate || "").slice(0, 160)}`,
  );
  const nextGoal = "下一项只登记不执行";
  const queuedTyped = await wd("POST", `/session/${session}/execute/sync`, {
    script: `const el = document.querySelector('textarea[name="next-goal"]'); if (!el) return false; const setter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set; setter.call(el, ${JSON.stringify(nextGoal)}); el.dispatchEvent(new Event('input', { bubbles: true })); return true;`,
    args: [],
  });
  const queuedClick = await clickButton(
    session,
    "//button[normalize-space()='登记到队列，不开始执行']",
  );
  let queuedText = "";
  const queuedDeadline = Date.now() + 10000;
  while (Date.now() < queuedDeadline) {
    const read = await wd("POST", `/session/${session}/execute/sync`, {
      script:
        "return document.body ? document.body.innerText.replace(/\\s+/g, ' ') : '';",
      args: [],
    });
    queuedText = String(read.json?.value || "");
    if (queuedText.includes(nextGoal) && queuedText.includes("没有开始执行")) {
      break;
    }
    await sleep(400);
  }
  await clickButton(session, "//button[normalize-space()='刷新状态']");
  await sleep(800);
  const queuedReload = await wd("POST", `/session/${session}/execute/sync`, {
    script:
      "return document.body ? document.body.innerText.replace(/\\s+/g, ' ') : '';",
    args: [],
  });
  const queuedAfter = String(queuedReload.json?.value || "");
  const queuedKept =
    queuedClick.status === 200 &&
    queuedAfter.includes(nextGoal) &&
    queuedAfter.includes("核对界面是否能保存任务") &&
    !queuedAfter.includes("证据已绑定");
  record(
    "queue-register",
    queuedKept ? "queued" : "not-queued",
    `http=${queuedTyped.status}/${queuedClick.status} kept=${queuedAfter.includes(nextGoal)}`,
  );
  const createDispatch = await wd("POST", `/session/${session}/execute/sync`, {
    script:
      "const node = document.querySelector('[aria-label=\"创建与派发\"]'); return node ? node.innerText.replace(/\\s+/g, ' ') : '';",
    args: [],
  });
  const createDispatchText = String(createDispatch.json?.value || "");
  const dispatchSeparate =
    createDispatchText.includes("保存计划不会派发") &&
    createDispatchText.includes("登记到队列不是派发");
  record(
    "create-dispatch",
    dispatchSeparate ? "separate" : "unclear",
    createDispatchText.slice(0, 240),
  );
  const automationName = "暂停核对";
  const automationTyped = await wd("POST", `/session/${session}/execute/sync`, {
    script: `const el = document.querySelector('input[name="automation-name"]'); if (!el) return false; const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set; setter.call(el, ${JSON.stringify(automationName)}); el.dispatchEvent(new Event('input', { bubbles: true })); return true;`,
    args: [],
  });
  const automationClick = await clickButton(
    session,
    "//button[normalize-space()='保存暂停的自动化']",
  );
  let automationText = "";
  const automationDeadline = Date.now() + 10000;
  while (Date.now() < automationDeadline) {
    const read = await wd("POST", `/session/${session}/execute/sync`, {
      script:
        "const node = document.querySelector('[aria-label=\"任务自动化\"]'); return node ? node.innerText.replace(/\\s+/g, ' ') : '';",
      args: [],
    });
    automationText = String(read.json?.value || "");
    if (
      automationText.includes("已保存暂停自动化") &&
      automationText.includes("不会自动执行")
    ) {
      break;
    }
    await sleep(400);
  }
  await clickButton(session, "//button[normalize-space()='刷新状态']");
  let automationAfter = { text: "", gate: "" };
  const automationReadDeadline = Date.now() + 10000;
  while (Date.now() < automationReadDeadline) {
    const automationReload = await wd(
      "POST",
      `/session/${session}/execute/sync`,
      {
        script:
          "const node = document.querySelector('[aria-label=\"任务自动化\"]'); const gate = document.querySelector('[aria-label=\"证据闸门\"]'); return JSON.stringify({ text: node ? node.innerText.replace(/\\s+/g, ' ') : '', gate: gate ? gate.innerText.replace(/\\s+/g, ' ') : '' });",
        args: [],
      },
    );
    try {
      automationAfter = JSON.parse(
        String(automationReload.json?.value || "{}"),
      );
    } catch {
      automationAfter = { text: "", gate: "" };
    }
    const text = String(automationAfter.text || "");
    if (
      text.includes("已保存暂停自动化 暂停核对") &&
      text.includes("触发：每 1 小时") &&
      text.includes("还没有运行记录")
    ) {
      break;
    }
    await sleep(400);
  }
  const automationKept =
    automationClick.status === 200 &&
    String(automationAfter.text || "").includes("已保存暂停自动化 暂停核对") &&
    String(automationAfter.text || "").includes("不会自动执行") &&
    String(automationAfter.text || "").includes("触发：每 1 小时") &&
    String(automationAfter.text || "").includes("执行者：Claude Code") &&
    String(automationAfter.text || "").includes("还没有运行记录") &&
    !String(automationAfter.gate || "").includes("证据已绑定");
  record(
    "automation-reload",
    automationKept ? "kept" : "missing",
    `http=${automationTyped.status}/${automationClick.status} ${String(automationAfter.text || "").slice(0, 240)}`,
  );
  const automationRunClick = await clickButton(
    session,
    "//button[normalize-space()='运行这一次']",
  );
  let automationRanText = "";
  const automationRunDeadline = Date.now() + 45000;
  while (Date.now() < automationRunDeadline) {
    const read = await wd("POST", `/session/${session}/execute/sync`, {
      script:
        "const node = document.querySelector('[aria-label=\"任务自动化\"]'); return node ? node.innerText.replace(/\\s+/g, ' ') : '';",
      args: [],
    });
    automationRanText = String(read.json?.value || "");
    if (
      automationRanText.includes("已有运行记录") &&
      automationRanText.includes("退出码：0") &&
      automationRanText.includes(
        "fixture-cli: session holder, not Claude Code",
      ) &&
      automationRanText.includes("定时仍是关闭的")
    ) {
      break;
    }
    await sleep(500);
  }
  const automationRan =
    automationRunClick.status === 200 &&
    automationRanText.includes("已有运行记录") &&
    automationRanText.includes("退出码：0") &&
    automationRanText.includes(
      "fixture-cli: session holder, not Claude Code",
    ) &&
    automationRanText.includes("定时仍是关闭的");
  record(
    "automation-run",
    automationRan ? "recorded" : "missing",
    `http=${automationRunClick.status} ${automationRanText.slice(0, 320)}`,
  );
  const resumeClick = await clickButton(
    session,
    "//button[normalize-space()='核实并接回任务']",
  );
  let resumeText = "";
  let resumeGate = "";
  const resumeDeadline = Date.now() + 10000;
  while (Date.now() < resumeDeadline) {
    const read = await wd("POST", `/session/${session}/execute/sync`, {
      script:
        "const card = document.querySelector('.task-card') || document.body; const gate = document.querySelector('[aria-label=\"证据闸门\"]'); return JSON.stringify({ text: card ? card.innerText.replace(/\\s+/g, ' ') : '', gate: gate ? gate.innerText.replace(/\\s+/g, ' ') : '' });",
      args: [],
    });
    try {
      const parsed = JSON.parse(String(read.json?.value || "{}"));
      resumeText = String(parsed.text || "");
      resumeGate = String(parsed.gate || "");
    } catch {
      resumeText = "";
      resumeGate = "";
    }
    if (resumeText.includes("已接回任务")) break;
    await sleep(400);
  }
  const taskResumed =
    resumeClick.status === 200 &&
    resumeText.includes("已接回任务") &&
    resumeText.includes("未开始执行") &&
    resumeGate.includes("尚未生成证据闸门") &&
    !resumeGate.includes("证据已绑定");
  const resumeAt = resumeText.indexOf("已接回任务");
  const resumeShown =
    resumeAt >= 0
      ? resumeText.slice(resumeAt, resumeAt + 40)
      : resumeText.slice(0, 280);
  record(
    "resume-task",
    taskResumed ? "returned" : "missing",
    `http=${resumeClick.status} ${resumeShown} gate=${resumeGate.slice(0, 120)}`,
  );
  const reviseTyped = await wd("POST", `/session/${session}/execute/sync`, {
    script: `const goal = document.querySelector('input[name="revised-goal"]'); const scope = document.querySelector('input[name="revised-scope"]'); if (!goal || !scope) return false; const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set; setter.call(goal, ${JSON.stringify(revisedGoal)}); setter.call(scope, ${JSON.stringify(revisedScope)}); goal.dispatchEvent(new Event('input', { bubbles: true })); scope.dispatchEvent(new Event('input', { bubbles: true })); return true;`,
    args: [],
  });
  const reviseClick = await clickButton(
    session,
    "//button[normalize-space()='保存修订，不派发']",
  );
  await clickButton(session, "//button[normalize-space()='刷新状态']");
  let reviseText = "";
  const reviseDeadline = Date.now() + 10000;
  while (Date.now() < reviseDeadline) {
    const read = await wd("POST", `/session/${session}/execute/sync`, {
      script:
        "const card = document.querySelector('.task-card'); return card ? card.innerText.replace(/\\s+/g, ' ') : '';",
      args: [],
    });
    reviseText = String(read.json?.value || "");
    if (
      reviseText.includes(revisedGoal) &&
      reviseText.includes("已接回任务") &&
      reviseText.includes("未开始执行")
    ) {
      break;
    }
    await sleep(400);
  }
  const planRevised =
    reviseTyped.json?.value === true &&
    reviseClick.status === 200 &&
    reviseText.includes(revisedGoal) &&
    reviseText.includes(revisedScope) &&
    reviseText.includes("已接回任务") &&
    reviseText.includes("未开始执行");
  const reviseAt = reviseText.indexOf(revisedGoal);
  const reviseShown =
    reviseAt >= 0
      ? reviseText.slice(
          Math.max(0, reviseAt - 24),
          reviseAt + revisedGoal.length + 24,
        )
      : reviseText.slice(0, 280);
  record(
    "revise-plan",
    planRevised ? "stored" : "missing",
    `http=${reviseTyped.status}/${reviseClick.status} ${reviseShown}`,
  );
  const ledgerFiles = [
    ...persistedTaskFiles(path.join(root, "localappdata")),
    ...persistedTaskFiles(path.join(root, "appdata")),
    ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Local"),
    ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Roaming"),
  ];
  const ledgerNotes = ledgerFiles.map((file) => {
    const phases =
      file.text.match(/recoveryRequired|waitingInput|running|reserved/g) || [];
    const states =
      file.text.match(/"state":"(unknown|failed|running|reported|blocked)"/g) ||
      [];
    return `${file.name} phases=${[...new Set(phases)].join("|") || "none"} states=${states.join("|") || "none"} nodes=${file.text.includes('"nodes"')}`;
  });
  let ledgerDetail = ledgerNotes.join(" ; ");
  if (!ledgerNotes.length) {
    const tops = ["localappdata", "appdata"].map((name) => {
      try {
        return `${name}=${fs.readdirSync(path.join(root, name)).slice(0, 12).join(",")}`;
      } catch (error) {
        return `${name}=${error instanceof Error ? error.message : "unreadable"}`;
      }
    });
    ledgerDetail = tops.join(" ");
  }
  record(
    "ledger",
    ledgerNotes.length ? "read" : "missing",
    ledgerDetail.slice(0, 700),
  );
  const resumeFileKept = ledgerFiles.some((file) =>
    file.text.includes("recoveredReserved"),
  );
  record(
    "resume-file",
    resumeFileKept ? "stored" : "missing",
    `recoveredReserved=${resumeFileKept}`,
  );
  if (
    executionResult === "not-observed" ||
    executionResult === "still-running"
  ) {
    const ledgerText = ledgerFiles
      .filter(
        (file) =>
          file.name === "agentterm-main-task-ledger.log" ||
          file.text.includes("核对界面是否能保存任务") ||
          file.text.includes("agentterm-gui-drive"),
      )
      .map((file) => file.text)
      .join("\n");
    if (
      ledgerText.includes("recoveryRequired") ||
      ledgerText.includes('"state":"unknown"')
    ) {
      executionResult = ledgerText.includes("recoveryRequired")
        ? "recovery-required"
        : "unknown";
    } else if (ledgerText.includes('"state":"failed"')) {
      executionResult = "failed";
    }
    record(
      "execution-ledger",
      executionResult,
      "taken from the persisted task record",
    );
  }
  const storedDocuments = latestTaskDocuments(ledgerFiles).filter(
    ({ document }) => {
      const plan = JSON.stringify(document.plan || {});
      return (
        plan.includes("核对界面是否能保存任务") ||
        plan.includes("agentterm-gui-drive")
      );
    },
  );
  const quotes = storedDocuments.map(({ name, document }) => {
    const events = Array.isArray(document.events) ? document.events : [];
    const states = events
      .map(
        (event) =>
          `${event.stepId || "none"}=${event.state || "none"}:${event.summary || ""}`,
      )
      .join(" | ");
    return `${name} workflow=${JSON.stringify(document.workflow ?? null)} events=${states || "none"}`;
  });
  const savedGraph = storedDocuments.find(
    ({ document }) =>
      document.workflow &&
      Array.isArray(document.workflow.nodes) &&
      document.workflow.nodes.length > 0,
  );
  const summaryNode = (savedGraph?.document.workflow?.nodes || []).find(
    (node) => node.name === "汇总 Bot",
  );
  const launchEvent = (savedGraph?.document.events || []).find(
    (event) =>
      event.stepId === summaryNode?.id &&
      event.state === "running" &&
      event.processIdentity &&
      Number.isInteger(event.processIdentity.pid) &&
      event.processIdentity.pid > 0 &&
      String(event.processIdentity.executable || "")
        .toLowerCase()
        .includes("claude.exe"),
  );
  record(
    "run-process",
    launchEvent ? "stored" : "missing",
    `identity=${JSON.stringify(launchEvent?.processIdentity || null)} evidence=${savedGraph?.document.evidence ? "present" : "null"}`,
  );
  const finishedEvent = (savedGraph?.document.events || []).find(
    (event) =>
      event.stepId === summaryNode?.id &&
      event.state === "reported" &&
      event.stop &&
      event.stop.requested === false &&
      event.stop.confirmed === true &&
      event.stop.reason === "进程正常退出，工作流节点完成",
  );
  record(
    "run-stop",
    finishedEvent ? "stored" : "missing",
    `stop=${JSON.stringify(finishedEvent?.stop || null)} evidence=${savedGraph?.document.evidence ? "present" : "null"}`,
  );
  record(
    "stored-workflow",
    savedGraph ? "saved-graph" : "absent",
    (quotes.join(" || ") || "no-task-document").slice(0, 1400),
  );
  record(
    "graph-nodes",
    savedGraph ? "saved-graph" : "default-worker-reviewer-path",
    savedGraph
      ? savedGraph.document.workflow.nodes
          .map((node) => {
            const event = [...(savedGraph.document.events || [])]
              .reverse()
              .find((item) => item.stepId === node.id);
            return `${node.id}(${node.role})=${event ? `${event.state}:${event.summary || ""}` : "no-event"}`;
          })
          .join(" ")
      : "no stored workflow; the fixed Worker to Reviewer path runs when workflow is absent",
  );
  const storedNotes = Array.isArray(savedGraph?.document.notes)
    ? savedGraph.document.notes
    : [];
  const noteFileKept =
    storedNotes.some((note) => String(note.body || "").includes(noteBody)) &&
    !savedGraph?.document.evidence;
  record(
    "note-file",
    noteFileKept ? "stored" : "missing",
    `notes=${JSON.stringify(storedNotes)} evidence=${savedGraph?.document.evidence ? "present" : "null"}`,
  );
  const replyFileKept =
    storedNotes.some((note) =>
      (Array.isArray(note.replies) ? note.replies : []).some(
        (reply) =>
          reply.id === "note-1-reply-1" &&
          String(reply.body || "").includes(replyBody),
      ),
    ) && !savedGraph?.document.evidence;
  record(
    "reply-file",
    replyFileKept ? "stored" : "missing",
    `notes=${JSON.stringify(storedNotes)} evidence=${savedGraph?.document.evidence ? "present" : "null"}`,
  );
  const placedNode = (savedGraph?.document.workflow?.nodes || []).find(
    (node) => node.name === "汇总 Bot",
  );
  const dragFileKept =
    Number.isInteger(placedNode?.x) &&
    Number.isInteger(placedNode?.y) &&
    placedNode.x >= 0 &&
    placedNode.x <= 2000 &&
    placedNode.y >= 0 &&
    placedNode.y <= 2000 &&
    !savedGraph?.document.evidence;
  record(
    "drag-file",
    dragFileKept ? "stored" : "missing",
    `node=${JSON.stringify(placedNode || null)} evidence=${savedGraph?.document.evidence ? "present" : "null"}`,
  );
  const joinEvents = Array.isArray(savedGraph?.document.events)
    ? savedGraph.document.events
    : [];
  const joinParents = (savedGraph?.document.workflow?.nodes || [])
    .filter((node) => node.role === "自定义")
    .map((node) => node.id);
  const workerStart = joinEvents.find(
    (event) => event.stepId === "worker" && event.state === "running",
  );
  const workerStartSummary = String(workerStart?.summary || "");
  const joinWaited =
    joinParents.length >= 2 &&
    joinParents.every((id) => workerStartSummary.includes(id)) &&
    !savedGraph?.document.evidence;
  record(
    "join-order",
    joinWaited ? "waited" : "not-waited",
    `worker-start=${workerStartSummary} parents=${joinParents.join(",")}`,
  );
  const storedSquad = savedGraph?.document.workflow?.squad;
  const squadFileKept =
    storedSquad?.name === "本机核对小队" &&
    Array.isArray(storedSquad.members) &&
    storedSquad.members.length >= 2 &&
    workerStartSummary.includes("本机小队：本机核对小队") &&
    !savedGraph?.document.evidence;
  record(
    "squad-file",
    squadFileKept ? "stored" : "missing",
    `squad=${JSON.stringify(storedSquad || null)} worker-start=${workerStartSummary} evidence=${savedGraph?.document.evidence ? "present" : "null"}`,
  );
  const planRevisedOnFile =
    savedGraph?.document.plan?.goal === revisedGoal &&
    savedGraph?.document.plan?.scope === revisedScope &&
    !savedGraph?.document.evidence;
  record(
    "revise-file",
    planRevisedOnFile ? "stored" : "missing",
    `goal=${String(savedGraph?.document.plan?.goal || "")} scope=${String(savedGraph?.document.plan?.scope || "")} evidence=${savedGraph?.document.evidence ? "present" : "null"}`,
  );
  const storedArtifact = (savedGraph?.document.artifacts || []).find(
    (item) => item.label === artifactLabel,
  );
  const artifactFileKept =
    storedArtifact?.relativePath === "check.md" &&
    storedArtifact?.version === 1 &&
    storedArtifact?.bytes === artifactBytes &&
    storedArtifact?.sha256 === artifactSha &&
    !savedGraph?.document.evidence;
  record(
    "artifact-file",
    artifactFileKept ? "stored" : "missing",
    `artifact=${JSON.stringify(storedArtifact || null)} evidence=${savedGraph?.document.evidence ? "present" : "null"}`,
  );
  const watchFileKept =
    savedGraph?.document.watch?.watching === true &&
    !savedGraph?.document.evidence;
  record(
    "watch-file",
    watchFileKept ? "stored" : "missing",
    `watch=${JSON.stringify(savedGraph?.document.watch || null)} evidence=${savedGraph?.document.evidence ? "present" : "null"}`,
  );
  const queuedHex = Buffer.from(nextGoal, "utf8").toString("hex");
  const queueFileKept =
    ledgerFiles.some((file) => file.text.includes(queuedHex)) &&
    [revisedGoal, "核对界面是否能保存任务"].includes(
      String(savedGraph?.document.plan?.goal || ""),
    ) &&
    !savedGraph?.document.evidence;
  record(
    "queue-file",
    queueFileKept ? "stored" : "missing",
    `queued-hex=${ledgerFiles.some((file) => file.text.includes(queuedHex))} active=${String(savedGraph?.document.plan?.goal || "")} evidence=${savedGraph?.document.evidence ? "present" : "null"}`,
  );
  const schedulePath = [
    root,
    path.join(root, "localappdata"),
    path.join(root, "appdata"),
    "C:\\Users\\runneradmin\\AppData\\Local",
    "C:\\Users\\runneradmin\\AppData\\Roaming",
  ]
    .map((dir) => findNamedFile(dir, "agentterm-scheduled-tasks.json"))
    .find(Boolean);
  let scheduleText = "";
  if (schedulePath) {
    try {
      scheduleText = fs.readFileSync(schedulePath, "utf8");
    } catch {
      scheduleText = "";
    }
  }
  const storedAutomation = savedGraph?.document.automation;
  const scheduleLines = scheduleText
    .split(/\n/)
    .map((line) => line.trim())
    .filter(Boolean);
  let latestSchedule = null;
  for (let index = scheduleLines.length - 1; index >= 0; index -= 1) {
    try {
      const parsed = JSON.parse(scheduleLines[index]);
      if (parsed && Array.isArray(parsed.tasks)) {
        latestSchedule = parsed;
        break;
      }
    } catch {
      // An older torn line is not the current schedule.
    }
  }
  const scheduledTask = latestSchedule?.tasks?.find(
    (task) => task?.name === "暂停核对",
  );
  const scheduledRun = scheduledTask?.runs?.[0];
  const automationFileKept =
    storedAutomation?.enabled === false &&
    storedAutomation?.name === "暂停核对" &&
    scheduledTask?.enabled === false &&
    scheduledTask?.toolId === "claude" &&
    (scheduledTask?.schedule?.minutes === 60 ||
      scheduledTask?.intervalMinutes === 60) &&
    scheduledRun?.status === "成功" &&
    scheduledRun?.exitCode === 0 &&
    String(scheduledRun?.output || "").includes(
      "fixture-cli: session holder, not Claude Code",
    ) &&
    !savedGraph?.document.evidence;
  record(
    "automation-file",
    automationFileKept ? "stored" : "missing",
    `automation=${JSON.stringify(storedAutomation || null)} schedule=${schedulePath || "missing"} scheduleEnabled=${String(scheduledTask?.enabled)} run=${JSON.stringify(scheduledRun || null)} evidence=${savedGraph?.document.evidence ? "present" : "null"}`,
  );

  const watchWasKept = steps.some(
    (step) => step.name === "watch-reload" && step.result === "kept",
  );
  let watchRestarted = false;
  let queueRestarted = false;
  let noteRestarted = false;
  let boardNoteRestarted = false;
  let boardReplyRestarted = false;
  let boardLinesKept = false;
  let boardCancelKept = false;
  let boardFileKept = false;
  let boardUnwatchKept = false;
  let boardRewatchKept = false;
  let boardFilterKept = false;
  let boardOpenKept = false;
  let boardResultNoteKept = false;
  let boardEvidenceKept = false;
  let boardReturnKept = false;
  let boardStateKept = false;
  let boardManualRunKept = false;
  let boardStoredRunKept = false;
  let boardPhaseKept = false;
  let boardScopeKept = false;
  let boardSquadKept = false;
  let runLinesKept = false;
  if (!watchWasKept) {
    record(
      "watch-restart",
      "skipped",
      "the same-window watch was not saved, so the app was not closed",
    );
  } else {
    await wd("DELETE", `/session/${session}`).catch(() => {});
    session = null;
    if (process.platform === "win32") {
      spawnSync("taskkill.exe", ["/F", "/IM", "agentterm.exe"], {
        encoding: "utf8",
      });
      for (let attempt = 0; attempt < 20; attempt += 1) {
        const listed = spawnSync(
          "tasklist.exe",
          ["/FI", "IMAGENAME eq agentterm.exe"],
          { encoding: "utf8" },
        );
        if (
          !String(listed.stdout || "")
            .toLowerCase()
            .includes("agentterm.exe")
        ) {
          break;
        }
        await sleep(500);
      }
    }
    await sleep(1500);
    let restartedId = null;
    for (let attempt = 0; attempt < 3 && !restartedId; attempt += 1) {
      const createdAgain = await wd("POST", "/session", {
        capabilities: {
          alwaysMatch: {
            browserName: "wry",
            "tauri:options": { application: exe },
          },
        },
      });
      restartedId =
        createdAgain.json?.value?.sessionId || createdAgain.json?.sessionId;
      if (!restartedId) await sleep(2000);
    }
    let restartWatch = "";
    let restartGate = "";
    let restartStatus = 0;
    if (restartedId) {
      session = restartedId;
      await wd("POST", `/session/${session}/timeouts`, { implicit: 1000 });
      const loadedDeadline = Date.now() + 30000;
      let taskLoaded = false;
      let reopenedBoard = "";
      while (Date.now() < loadedDeadline) {
        const read = await wd("POST", `/session/${session}/execute/sync`, {
          script:
            "return document.body ? document.body.innerText.replace(/\\s+/g, ' ') : '';",
          args: [],
        });
        reopenedBoard = String(read.json?.value || "");
        if (
          reopenedBoard.includes(revisedGoal) &&
          reopenedBoard.includes(nextGoal) &&
          reopenedBoard.includes("排队中")
        ) {
          taskLoaded = true;
          break;
        }
        await sleep(500);
      }
      const queueAt = reopenedBoard.indexOf(nextGoal);
      const queueSlice =
        queueAt >= 0
          ? reopenedBoard.slice(queueAt, queueAt + nextGoal.length + 8)
          : "";
      queueRestarted =
        taskLoaded &&
        reopenedBoard.includes(revisedGoal) &&
        reopenedBoard.includes(nextGoal) &&
        reopenedBoard.includes("排队中");
      noteRestarted =
        reopenedBoard.includes(noteBody) && reopenedBoard.includes(replyBody);
      boardPhaseKept =
        taskLoaded && reopenedBoard.includes("已接回任务 · 未开始执行");
      boardScopeKept =
        taskLoaded &&
        reopenedBoard.includes(revisedScope) &&
        reopenedBoard.includes("一次只执行一个");
      boardSquadKept =
        taskLoaded && reopenedBoard.includes("本机小队 本机核对小队");
      record(
        "board-phase",
        boardPhaseKept ? "kept" : "missing",
        boardPhaseKept
          ? "已接回任务 · 未开始执行"
          : `board=${reopenedBoard.slice(0, 180)}`,
      );
      record(
        "board-scope",
        boardScopeKept ? "kept" : "missing",
        boardScopeKept
          ? `${revisedScope} 一次只执行一个`
          : `board=${reopenedBoard.slice(0, 180)}`,
      );
      record(
        "board-squad",
        boardSquadKept ? "kept" : "missing",
        boardSquadKept
          ? "本机小队 本机核对小队"
          : `board=${reopenedBoard.slice(0, 180)}`,
      );
      record(
        "queue-restart",
        queueRestarted ? "kept" : "missing",
        queueRestarted
          ? `${queueSlice} 排队中`
          : `unloaded=${reopenedBoard.slice(0, 180)}`,
      );
      const boardEvidenceRead = await wd(
        "POST",
        `/session/${session}/execute/sync`,
        {
          script:
            "const node = document.querySelector('[aria-label=\"画布上的证据\"]'); return node ? node.innerText.replace(/\\s+/g, ' ') : '';",
          args: [],
        },
      );
      const boardEvidenceText = String(boardEvidenceRead.json?.value || "");
      boardEvidenceKept =
        boardEvidenceText.includes("尚未生成证据闸门") &&
        !boardEvidenceText.includes("证据已绑定");
      record(
        "board-evidence",
        boardEvidenceKept ? "kept" : "missing",
        boardEvidenceKept
          ? "尚未生成证据闸门"
          : `board=${boardEvidenceText.slice(0, 180)}`,
      );
      const boardLineRead = await wd(
        "POST",
        `/session/${session}/execute/sync`,
        {
          script:
            "const node = document.querySelector('[aria-label=\"画布上的执行记录\"]'); return node ? node.innerText.replace(/\\s+/g, ' ') : '';",
          args: [],
        },
      );
      const boardLineText = String(boardLineRead.json?.value || "");
      boardLinesKept =
        boardLineText.includes("记录的开始") &&
        boardLineText.includes("记录的结果") &&
        boardLineText.includes("一次只执行一个");
      boardReturnKept = boardLineText.includes("验收未通过，已退回");
      boardStateKept =
        boardLineText.includes("此步骤未通过") &&
        boardLineText.includes("结果已提交");
      record(
        "board-state",
        boardStateKept ? "kept" : "missing",
        boardStateKept
          ? "此步骤未通过 结果已提交"
          : `board=${boardLineText.slice(0, 180)}`,
      );
      record(
        "board-return",
        boardReturnKept ? "kept" : "missing",
        boardReturnKept
          ? "验收未通过，已退回"
          : `board=${boardLineText.slice(0, 180)}`,
      );
      const filterTyped = await wd("POST", `/session/${session}/execute/sync`, {
        script:
          "const el = document.querySelector('input[name=\"board-record-query\"]'); if (!el) return false; const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value').set; setter.call(el, '旁路 Bot'); el.dispatchEvent(new Event('input', { bubbles: true })); return true;",
        args: [],
      });
      let filtered = "";
      const filterDeadline = Date.now() + 10000;
      while (Date.now() < filterDeadline) {
        const read = await wd("POST", `/session/${session}/execute/sync`, {
          script:
            "const node = document.querySelector('[aria-label=\"筛选后的执行记录\"]'); return node ? node.innerText.replace(/\\s+/g, ' ') : '';",
          args: [],
        });
        filtered = String(read.json?.value || "");
        if (filtered.includes("旁路 Bot") && !filtered.includes("汇总 Bot"))
          break;
        await sleep(400);
      }
      boardFilterKept =
        filterTyped.status === 200 &&
        filterTyped.json?.value === true &&
        filtered.includes("旁路 Bot") &&
        !filtered.includes("汇总 Bot") &&
        !filtered.includes("没有匹配的执行记录");
      const openedRecord = await clickButton(
        session,
        "//button[normalize-space()='查看旁路 Bot的已保存记录']",
      );
      let openedText = "";
      const openedDeadline = Date.now() + 10000;
      while (Date.now() < openedDeadline) {
        const read = await wd("POST", `/session/${session}/execute/sync`, {
          script:
            "const node = document.querySelector('[aria-label=\"画布上的本次记录\"]'); return node ? node.innerText.replace(/\\s+/g, ' ') : '';",
          args: [],
        });
        openedText = String(read.json?.value || "");
        if (
          openedText.includes("没有工具级步骤") &&
          (openedText.includes("已记录耗时") ||
            openedText.includes("这次记录没有工具级步骤、耗时或费用"))
        ) {
          break;
        }
        await sleep(400);
      }
      const openedDurations = durationsForNode("旁路 Bot");
      boardOpenKept =
        boardFilterKept &&
        openedRecord.status === 200 &&
        openedText.includes("记录的结果") &&
        (openedText.includes("启动进程") ||
          openedText.includes("这次记录没有记下启动进程")) &&
        (openedText.includes("停止记录") ||
          openedText.includes("这次记录没有停下进程的记录")) &&
        timingTextKept(openedText, openedDurations) &&
        fixtureNotModelKept(openedText);
      record(
        "board-open",
        boardOpenKept ? "kept" : "missing",
        boardOpenKept
          ? "已记录耗时与文件一致，没有工具步骤或费用"
          : `http=${openedRecord.status} durations=${openedDurations.join(",") || "none"} opened=${openedText.slice(0, 220)}`,
      );
      const resultNoteBody = "已保存结果 旁路 Bot：";
      const resultNoteClick = await clickButton(
        session,
        "//button[normalize-space()='把旁路 Bot的结果记进留言']",
      );
      let resultNoteSeen = "";
      const resultNoteDeadline = Date.now() + 10000;
      while (Date.now() < resultNoteDeadline) {
        const read = await wd("POST", `/session/${session}/execute/sync`, {
          script:
            "const note = document.querySelector('[aria-label=\"任务留言\"]'); return note ? note.innerText.replace(/\\s+/g, ' ') : '';",
          args: [],
        });
        resultNoteSeen = String(read.json?.value || "");
        if (resultNoteSeen.includes(resultNoteBody)) break;
        await sleep(400);
      }
      const resultNoteFiles = [
        ...persistedTaskFiles(path.join(root, "localappdata")),
        ...persistedTaskFiles(path.join(root, "appdata")),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Local"),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Roaming"),
      ];
      const resultNoteDocument = latestTaskDocuments(resultNoteFiles).find(
        ({ document }) =>
          JSON.stringify(document.notes || "").includes(resultNoteBody),
      );
      boardResultNoteKept =
        boardOpenKept &&
        resultNoteClick.status === 200 &&
        resultNoteSeen.includes(resultNoteBody) &&
        Boolean(resultNoteDocument) &&
        !resultNoteDocument.document.evidence;
      record(
        "board-result-note",
        boardResultNoteKept ? "kept" : "missing",
        boardResultNoteKept
          ? `${resultNoteBody} evidence=null`
          : `http=${resultNoteClick.status} seen=${resultNoteSeen.slice(0, 180)} file=${resultNoteDocument ? "stored" : "missing"}`,
      );
      record(
        "board-filter",
        boardFilterKept ? "kept" : "missing",
        boardFilterKept
          ? "旁路 Bot"
          : `http=${filterTyped.status} filtered=${filtered.slice(0, 180)}`,
      );
      record(
        "board-lines",
        boardLinesKept ? "kept" : "missing",
        boardLinesKept
          ? boardLineText.slice(
              Math.max(0, boardLineText.indexOf("记录的开始")),
              Math.max(0, boardLineText.indexOf("记录的开始")) + 80,
            )
          : `board=${boardLineText.slice(0, 180)}`,
      );
      record(
        "note-restart",
        noteRestarted ? "kept" : "missing",
        noteRestarted
          ? `${noteBody} ${replyBody}`
          : `unloaded=${reopenedBoard.slice(0, 180)}`,
      );
      let boardReady = false;
      const boardDeadline = Date.now() + 15000;
      while (Date.now() < boardDeadline) {
        const found = await wd("POST", `/session/${session}/execute/sync`, {
          script:
            "const el = document.querySelector('textarea[name=\"board-note\"]'); if (el) el.scrollIntoView(); return Boolean(el);",
          args: [],
        });
        if (found.json?.value === true) {
          boardReady = true;
          break;
        }
        await sleep(400);
      }
      let boardTyped = { status: 0 };
      let boardClick = { status: 0, how: "", body: "" };
      let boardSeen = "";
      if (boardReady) {
        boardTyped = await wd("POST", `/session/${session}/execute/sync`, {
          script: `const el = document.querySelector('textarea[name="board-note"]'); if (!el) return false; const setter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set; setter.call(el, ${JSON.stringify(boardNoteBody)}); el.dispatchEvent(new Event('input', { bubbles: true })); const form = el.closest('form'); if (form) form.requestSubmit(); return el.value === ${JSON.stringify(boardNoteBody)};`,
          args: [],
        });
        boardClick = await clickButton(
          session,
          "//button[normalize-space()='记到这项任务']",
        );
        const seenDeadline = Date.now() + 10000;
        while (Date.now() < seenDeadline) {
          const read = await wd("POST", `/session/${session}/execute/sync`, {
            script:
              "const note = document.querySelector('[aria-label=\"任务留言\"]'); return note ? note.innerText.replace(/\\s+/g, ' ') : '';",
            args: [],
          });
          boardSeen = String(read.json?.value || "");
          if (boardSeen.includes(boardNoteBody)) break;
          await sleep(400);
        }
      }
      const boardFiles = [
        ...persistedTaskFiles(path.join(root, "localappdata")),
        ...persistedTaskFiles(path.join(root, "appdata")),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Local"),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Roaming"),
      ];
      const boardDocument = latestTaskDocuments(boardFiles).find(
        ({ document }) =>
          JSON.stringify(document.notes || "").includes(boardNoteBody),
      );
      boardNoteRestarted =
        boardReady &&
        boardTyped.status === 200 &&
        boardTyped.json?.value === true &&
        boardClick.status === 200 &&
        boardSeen.includes(boardNoteBody) &&
        Boolean(boardDocument) &&
        !boardDocument.document.evidence;
      let boardNoteError = "";
      if (!boardNoteRestarted) {
        const errorRead = await wd("POST", `/session/${session}/execute/sync`, {
          script:
            "const node = document.querySelector('.feedback-error'); return node ? node.innerText.replace(/\\s+/g, ' ').slice(0, 180) : '';",
          args: [],
        });
        boardNoteError = String(errorRead.json?.value || "");
      }
      record(
        "board-note",
        boardNoteRestarted ? "kept" : "missing",
        boardNoteRestarted
          ? `${boardNoteBody} evidence=null`
          : `ready=${boardReady} http=${boardTyped.status}/${boardClick.status} value=${String(boardTyped.json?.value)} seen=${boardSeen.slice(0, 180)} file=${boardDocument ? "stored" : "missing"} error=${boardNoteError}`,
      );
      const replyOpen = await clickButton(
        session,
        "//button[normalize-space()='在画布回复note-1']",
      );
      const replyTyped = await wd("POST", `/session/${session}/execute/sync`, {
        script: `const el = document.querySelector('textarea[name="board-reply-note-1"]'); if (!el) return false; el.scrollIntoView(); const setter = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value').set; setter.call(el, ${JSON.stringify(boardReplyBody)}); el.dispatchEvent(new Event('input', { bubbles: true })); const ready = el.value === ${JSON.stringify(boardReplyBody)}; const form = el.closest('form'); if (ready && form) form.requestSubmit(); return ready;`,
        args: [],
      });
      const replySaved = await clickButton(
        session,
        "//button[normalize-space()='记上这条回复']",
      );
      let replySeen = "";
      const replyDeadline = Date.now() + 10000;
      while (Date.now() < replyDeadline) {
        const read = await wd("POST", `/session/${session}/execute/sync`, {
          script:
            "const note = document.querySelector('[aria-label=\"任务留言\"]'); return note ? note.innerText.replace(/\\s+/g, ' ') : '';",
          args: [],
        });
        replySeen = String(read.json?.value || "");
        if (replySeen.includes(boardReplyBody)) break;
        await sleep(400);
      }
      const replyFiles = [
        ...persistedTaskFiles(path.join(root, "localappdata")),
        ...persistedTaskFiles(path.join(root, "appdata")),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Local"),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Roaming"),
      ];
      const replyDocument = latestTaskDocuments(replyFiles).find(
        ({ document }) =>
          JSON.stringify(document.notes || "").includes(boardReplyBody),
      );
      boardReplyRestarted =
        replyOpen.status === 200 &&
        replyTyped.status === 200 &&
        replyTyped.json?.value === true &&
        replySaved.status === 200 &&
        replySeen.includes(boardReplyBody) &&
        Boolean(replyDocument) &&
        !replyDocument.document.evidence;
      record(
        "board-reply",
        boardReplyRestarted ? "kept" : "missing",
        boardReplyRestarted
          ? `${boardReplyBody} evidence=null`
          : `http=${replyOpen.status}/${replyTyped.status}/${replySaved.status} value=${String(replyTyped.json?.value)} seen=${replySeen.slice(0, 180)} file=${replyDocument ? "stored" : "missing"}`,
      );
      const cancelOpen = await clickButton(
        session,
        "//button[normalize-space()='取消这项排队']",
      );
      const cancelConfirm = await clickButton(
        session,
        "//button[normalize-space()='确认取消这项排队']",
      );
      let cancelSeen = "";
      const cancelDeadline = Date.now() + 10000;
      while (Date.now() < cancelDeadline) {
        const read = await wd("POST", `/session/${session}/execute/sync`, {
          script:
            "return document.body ? document.body.innerText.replace(/\\s+/g, ' ') : '';",
          args: [],
        });
        cancelSeen = String(read.json?.value || "");
        if (
          cancelSeen.includes("已取消排队") &&
          !cancelSeen.includes(nextGoal)
        ) {
          break;
        }
        await sleep(400);
      }
      const cancelFiles = [
        ...persistedTaskFiles(path.join(root, "localappdata")),
        ...persistedTaskFiles(path.join(root, "appdata")),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Local"),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Roaming"),
      ];
      const ledger = cancelFiles.find(
        (file) => file.name === "agentterm-main-task-ledger.log",
      );
      const ledgerLines = String(ledger?.text || "")
        .split(/\n/)
        .map((line) => line.trim())
        .filter((line) => line.includes("\t"));
      const latestLedger = ledgerLines.at(-1) || "";
      const primaryAfterCancel = latestTaskDocuments(cancelFiles).find(
        ({ document }) =>
          String(document.plan?.goal || "").includes(revisedGoal),
      );
      boardCancelKept =
        queueRestarted &&
        cancelOpen.status === 200 &&
        cancelConfirm.status === 200 &&
        cancelSeen.includes("已取消排队，任务文档和历史记录仍然保留。") &&
        cancelSeen.includes(revisedGoal) &&
        !cancelSeen.includes(nextGoal) &&
        ledgerLines.some((line) => line.includes(queuedHex)) &&
        !latestLedger.includes(queuedHex) &&
        Boolean(primaryAfterCancel) &&
        !primaryAfterCancel.document.evidence;
      record(
        "board-cancel",
        boardCancelKept ? "kept" : "missing",
        boardCancelKept
          ? "已取消排队 evidence=null"
          : `http=${cancelOpen.status}/${cancelConfirm.status} seen=${cancelSeen.slice(0, 180)} latestHasQueue=${latestLedger.includes(queuedHex)}`,
      );
      const fileOpen = await clickButton(
        session,
        `//button[normalize-space()='在画布查看${artifactLabel}']`,
      );
      let fileSeen = "";
      const fileDeadline = Date.now() + 10000;
      while (Date.now() < fileDeadline) {
        const read = await wd("POST", `/session/${session}/execute/sync`, {
          script:
            "const node = document.querySelector('[aria-label=\"画布上的文件内容\"]'); const gate = document.querySelector('[aria-label=\"证据闸门\"]'); return JSON.stringify({ file: node ? node.innerText.replace(/\\s+/g, ' ') : '', gate: gate ? gate.innerText.replace(/\\s+/g, ' ') : '' });",
          args: [],
        });
        try {
          const parsed = JSON.parse(String(read.json?.value || "{}"));
          fileSeen = String(parsed.file || "");
          if (
            fileSeen.includes("这条交付只属于当前任务") &&
            !String(parsed.gate || "").includes("证据已绑定")
          ) {
            break;
          }
        } catch {
          fileSeen = "";
        }
        await sleep(400);
      }
      const fileDocs = [
        ...persistedTaskFiles(path.join(root, "localappdata")),
        ...persistedTaskFiles(path.join(root, "appdata")),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Local"),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Roaming"),
      ];
      const fileDocument = latestTaskDocuments(fileDocs).find(({ document }) =>
        String(document.plan?.goal || "").includes(revisedGoal),
      );
      boardFileKept =
        fileOpen.status === 200 &&
        fileSeen.includes("这条交付只属于当前任务") &&
        Boolean(fileDocument) &&
        !fileDocument.document.evidence;
      record(
        "board-file",
        boardFileKept ? "kept" : "missing",
        boardFileKept
          ? "这条交付只属于当前任务 evidence=null"
          : `http=${fileOpen.status} seen=${fileSeen.slice(0, 180)} evidence=${fileDocument?.document.evidence ? "present" : "null"}`,
      );
      let consoleAgain = null;
      const consoleAgainDeadline = Date.now() + 30000;
      if (taskLoaded) {
        while (Date.now() < consoleAgainDeadline) {
          consoleAgain = await find(
            session,
            "xpath",
            "//button[normalize-space()='打开任务控制台']",
          );
          if (consoleAgain.id) break;
          await sleep(1000);
        }
        if (consoleAgain?.id) {
          const openedAgain = await clickButton(
            session,
            "//button[normalize-space()='打开任务控制台']",
          );
          restartStatus = openedAgain.status;
        }
        const restartDeadline = Date.now() + 25000;
        while (Date.now() < restartDeadline) {
          const read = await wd("POST", `/session/${session}/execute/sync`, {
            script:
              "const watch = document.querySelector('[aria-label=\"任务留意\"]'); const gate = document.querySelector('[aria-label=\"证据闸门\"]'); return JSON.stringify({ watch: watch ? watch.innerText.replace(/\\s+/g, ' ') : '', gate: gate ? gate.innerText.replace(/\\s+/g, ' ') : '' });",
            args: [],
          });
          try {
            const parsed = JSON.parse(String(read.json?.value || "{}"));
            restartWatch = String(parsed.watch || "");
            restartGate = String(parsed.gate || "");
          } catch {
            restartWatch = "";
            restartGate = "";
          }
          if (restartWatch.includes("正在留意这项任务")) break;
          await sleep(500);
        }
        const lines = await wd("POST", `/session/${session}/execute/sync`, {
          script:
            "const card = document.querySelector('.task-card'); return card ? card.innerText.replace(/\\s+/g, ' ') : '';",
          args: [],
        });
        const lineText = String(lines.json?.value || "");
        runLinesKept =
          lineText.includes("记录的开始") && lineText.includes("记录的结果");
        record(
          "run-lines",
          runLinesKept ? "kept" : "missing",
          runLinesKept
            ? lineText.slice(
                Math.max(0, lineText.indexOf("记录的开始")),
                Math.max(0, lineText.indexOf("记录的开始")) + 80,
              )
            : `card=${lineText.slice(0, 180)}`,
        );
        if (!restartWatch) {
          const body = await wd("POST", `/session/${session}/execute/sync`, {
            script:
              "const card = document.querySelector('.task-card'); const text = card ? card.innerText : (document.body ? document.body.innerText : ''); return text.replace(/\\s+/g, ' ').slice(0, 240);",
            args: [],
          });
          restartWatch = `card=${String(body.json?.value || "")}`;
        }
      } else {
        const body = await wd("POST", `/session/${session}/execute/sync`, {
          script:
            "return document.body ? document.body.innerText.replace(/\\s+/g, ' ').slice(0, 240) : '';",
          args: [],
        });
        restartWatch = `unloaded=${String(body.json?.value || "")}`;
      }
    }
    watchRestarted =
      Boolean(restartedId) &&
      restartStatus === 200 &&
      restartWatch.includes("正在留意这项任务") &&
      restartGate.includes("尚未生成证据闸门") &&
      !restartGate.includes("证据已绑定");
    record(
      "watch-restart",
      watchRestarted ? "kept" : "missing",
      `session=${restartedId || "none"} http=${restartStatus} ${restartWatch.slice(0, 180)} gate=${restartGate.slice(0, 120)}`,
    );
    if (watchRestarted && session) {
      const unwatch = await clickButton(
        session,
        "//button[normalize-space()='在画布停止留意']",
      );
      let unwatchSeen = "";
      const unwatchDeadline = Date.now() + 10000;
      while (Date.now() < unwatchDeadline) {
        const read = await wd("POST", `/session/${session}/execute/sync`, {
          script:
            "const node = document.querySelector('[aria-label=\"画布上的留意\"]'); return node ? node.innerText.replace(/\\s+/g, ' ') : '';",
          args: [],
        });
        unwatchSeen = String(read.json?.value || "");
        if (
          unwatchSeen.includes("还没有留意这项任务") &&
          !unwatchSeen.includes("正在留意这项任务")
        ) {
          break;
        }
        await sleep(400);
      }
      const unwatchFiles = [
        ...persistedTaskFiles(path.join(root, "localappdata")),
        ...persistedTaskFiles(path.join(root, "appdata")),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Local"),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Roaming"),
      ];
      const unwatchDocument = latestTaskDocuments(unwatchFiles).find(
        ({ document }) =>
          String(document.plan?.goal || "").includes(revisedGoal),
      );
      boardUnwatchKept =
        unwatch.status === 200 &&
        unwatchSeen.includes("还没有留意这项任务") &&
        !unwatchSeen.includes("正在留意这项任务") &&
        Boolean(unwatchDocument) &&
        !unwatchDocument.document.watch?.watching &&
        !unwatchDocument.document.evidence;
      const rewatch = await clickButton(
        session,
        "//button[normalize-space()='在画布留意这项任务']",
      );
      let rewatchSeen = "";
      const rewatchDeadline = Date.now() + 10000;
      while (Date.now() < rewatchDeadline) {
        const read = await wd("POST", `/session/${session}/execute/sync`, {
          script:
            "const node = document.querySelector('[aria-label=\"画布上的留意\"]'); return node ? node.innerText.replace(/\\s+/g, ' ') : '';",
          args: [],
        });
        rewatchSeen = String(read.json?.value || "");
        if (
          rewatchSeen.includes("正在留意这项任务") &&
          rewatchSeen.includes("在画布停止留意")
        ) {
          break;
        }
        await sleep(400);
      }
      const rewatchFiles = [
        ...persistedTaskFiles(path.join(root, "localappdata")),
        ...persistedTaskFiles(path.join(root, "appdata")),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Local"),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Roaming"),
      ];
      const rewatchDocument = latestTaskDocuments(rewatchFiles).find(
        ({ document }) =>
          String(document.plan?.goal || "").includes(revisedGoal),
      );
      boardRewatchKept =
        boardUnwatchKept &&
        rewatch.status === 200 &&
        rewatchSeen.includes("正在留意这项任务") &&
        rewatchDocument?.document.watch?.watching === true &&
        !rewatchDocument.document.evidence;
      record(
        "board-rewatch",
        boardRewatchKept ? "kept" : "missing",
        boardRewatchKept
          ? "正在留意这项任务 evidence=null"
          : `http=${rewatch.status} seen=${rewatchSeen.slice(0, 180)} file=${rewatchDocument?.document.watch ? "watching" : "absent"}`,
      );
      const scheduleRuns = (text) => {
        const lines = String(text || "")
          .split(/\n/)
          .map((line) => line.trim())
          .filter((line) => line.startsWith("{"));
        for (let index = lines.length - 1; index >= 0; index -= 1) {
          try {
            const parsed = JSON.parse(lines[index]);
            const task = parsed?.tasks?.find(
              (item) => item?.name === "暂停核对",
            );
            if (task) return task;
          } catch {
            // An older torn line is not the current schedule.
          }
        }
        return null;
      };
      const readSchedule = () => {
        const found = [
          root,
          path.join(root, "localappdata"),
          path.join(root, "appdata"),
          "C:\\Users\\runneradmin\\AppData\\Local",
          "C:\\Users\\runneradmin\\AppData\\Roaming",
        ]
          .map((dir) => findNamedFile(dir, "agentterm-scheduled-tasks.json"))
          .find(Boolean);
        if (!found) return "";
        try {
          return fs.readFileSync(found, "utf8");
        } catch {
          return "";
        }
      };
      const beforeTask = scheduleRuns(readSchedule());
      const beforeRuns = Array.isArray(beforeTask?.runs)
        ? beforeTask.runs.length
        : 0;
      let storedSeen = "";
      const storedDeadline = Date.now() + 10000;
      while (Date.now() < storedDeadline) {
        const read = await wd("POST", `/session/${session}/execute/sync`, {
          script:
            "const node = document.querySelector('[aria-label=\"画布上的暂停自动化\"]'); return node ? node.innerText.replace(/\\s+/g, ' ') : '';",
          args: [],
        });
        storedSeen = String(read.json?.value || "");
        if (
          beforeTask?.enabled === false &&
          beforeRuns >= 1 &&
          storedSeen.includes(`共 ${beforeRuns} 次`) &&
          storedSeen.includes("定时仍是关闭的") &&
          storedSeen.includes("fixture-cli: session holder, not Claude Code")
        ) {
          break;
        }
        await sleep(400);
      }
      const storedDocs = [
        ...persistedTaskFiles(path.join(root, "localappdata")),
        ...persistedTaskFiles(path.join(root, "appdata")),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Local"),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Roaming"),
      ];
      const storedDocument = latestTaskDocuments(storedDocs).find(
        ({ document }) =>
          String(document.plan?.goal || "").includes(revisedGoal),
      );
      boardStoredRunKept =
        beforeTask?.enabled === false &&
        beforeRuns >= 1 &&
        storedSeen.includes(`共 ${beforeRuns} 次`) &&
        storedSeen.includes("定时仍是关闭的") &&
        storedSeen.includes("fixture-cli: session holder, not Claude Code") &&
        Boolean(storedDocument) &&
        !storedDocument.document.evidence;
      record(
        "board-stored-run",
        boardStoredRunKept ? "kept" : "missing",
        boardStoredRunKept
          ? `共 ${beforeRuns} 次 定时仍是关闭的 evidence=null`
          : `runs=${beforeRuns} enabled=${String(beforeTask?.enabled)} seen=${storedSeen.slice(0, 180)}`,
      );
      const manual = await clickButton(
        session,
        "//button[normalize-space()='在画布手动跑一次']",
      );
      let manualSeen = "";
      let afterTask = null;
      const manualDeadline = Date.now() + 60000;
      while (Date.now() < manualDeadline) {
        const read = await wd("POST", `/session/${session}/execute/sync`, {
          script:
            "const node = document.querySelector('[aria-label=\"画布上的暂停自动化\"]'); return node ? node.innerText.replace(/\\s+/g, ' ') : '';",
          args: [],
        });
        manualSeen = String(read.json?.value || "");
        afterTask = scheduleRuns(readSchedule());
        const afterRuns = Array.isArray(afterTask?.runs)
          ? afterTask.runs.length
          : 0;
        if (
          manual.status === 200 &&
          afterTask?.enabled === false &&
          afterRuns > beforeRuns &&
          manualSeen.includes("定时仍是关闭的") &&
          manualSeen.includes("fixture-cli: session holder, not Claude Code")
        ) {
          break;
        }
        await sleep(400);
      }
      const manualDocs = [
        ...persistedTaskFiles(path.join(root, "localappdata")),
        ...persistedTaskFiles(path.join(root, "appdata")),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Local"),
        ...persistedTaskFiles("C:\\Users\\runneradmin\\AppData\\Roaming"),
      ];
      const manualDocument = latestTaskDocuments(manualDocs).find(
        ({ document }) =>
          String(document.plan?.goal || "").includes(revisedGoal),
      );
      const afterRuns = Array.isArray(afterTask?.runs)
        ? afterTask.runs.length
        : 0;
      boardManualRunKept =
        manual.status === 200 &&
        afterTask?.enabled === false &&
        afterRuns > beforeRuns &&
        manualSeen.includes("定时仍是关闭的") &&
        manualSeen.includes("fixture-cli: session holder, not Claude Code") &&
        Boolean(manualDocument) &&
        !manualDocument.document.evidence;
      record(
        "board-manual-run",
        boardManualRunKept ? "kept" : "missing",
        boardManualRunKept
          ? "定时仍是关闭的 fixture-cli evidence=null"
          : `http=${manual.status} runs=${beforeRuns}->${afterRuns} enabled=${String(afterTask?.enabled)} seen=${manualSeen.slice(0, 180)}`,
      );
      record(
        "board-unwatch",
        boardUnwatchKept ? "kept" : "missing",
        boardUnwatchKept
          ? "还没有留意这项任务 evidence=null"
          : `http=${unwatch.status} seen=${unwatchSeen.slice(0, 180)}`,
      );
    }
  }

  const performed = {
    create:
      steps.some(
        (step) => step.name === "create-task" && step.result === "saved",
      ) &&
      steps.some(
        (step) =>
          step.name === "project-path" && step.result === "prepared-folder",
      ),
    link: steps.some(
      (step) => step.name === "link-session" && step.result === "clicked",
    ),
    click: steps.some(
      (step) =>
        step.name === "click-node" && step.result.startsWith("selected"),
    ),
    trigger: steps.some(
      (step) => step.name === "trigger" && step.result === "clicked",
    ),
  };
  const failClosed = ["recovery-required", "unknown", "failed"].includes(
    executionResult,
  );
  const customGraph = steps.some(
    (step) =>
      step.name === "stored-workflow" &&
      step.detail.includes("汇总 Bot") &&
      step.detail.includes("自定义"),
  );
  const nodeDetail =
    steps.find((step) => step.name === "graph-nodes")?.detail || "";
  const reviewerFailed =
    customGraph &&
    nodeDetail.includes("worker(Worker)=reported") &&
    nodeDetail.includes("(自定义)=reported") &&
    nodeDetail.includes("reviewer(Reviewer)=failed") &&
    nodeDetail.includes("退回执行") &&
    !nodeDetail.includes("no-event") &&
    !nodeDetail.includes("unknown");
  const gateDetail =
    steps.find((step) => step.name === "send-back")?.detail || "";
  const evidenceText = gateDetail.includes("证据已绑定")
    ? "bound"
    : gateDetail.includes("尚未生成证据闸门")
      ? "absent"
      : "unseen";
  record("evidence-gate", evidenceText);
  const sentBack = steps.some(
    (step) => step.name === "send-back" && step.result === "returned",
  );
  const openedRecord = steps.some(
    (step) => step.name === "run-record" && step.result === "opened",
  );
  const runReturned = steps.some(
    (step) => step.name === "run-return" && step.result === "returned",
  );
  const runFiltered = steps.some(
    (step) => step.name === "run-search" && step.result === "filtered",
  );
  const noteReloaded = steps.some(
    (step) => step.name === "note-reload" && step.result === "kept",
  );
  const noteStored = steps.some(
    (step) => step.name === "note-file" && step.result === "stored",
  );
  const noteGate = steps.find((step) => step.name === "note-gate")?.result;
  const replyReloaded = steps.some(
    (step) => step.name === "reply-reload" && step.result === "kept",
  );
  const replyStored = steps.some(
    (step) => step.name === "reply-file" && step.result === "stored",
  );
  const replyGate = steps.find((step) => step.name === "reply-gate")?.result;
  const dragMoved = steps.some(
    (step) => step.name === "drag-move" && step.result === "moved",
  );
  const dragReloaded = steps.some(
    (step) => step.name === "drag-reload" && step.result === "kept",
  );
  const dragStored = steps.some(
    (step) => step.name === "drag-file" && step.result === "stored",
  );
  const joinOrdered = steps.some(
    (step) => step.name === "join-order" && step.result === "waited",
  );
  const watchReloaded = steps.some(
    (step) => step.name === "watch-reload" && step.result === "kept",
  );
  const artifactRecorded = steps.some(
    (step) => step.name === "artifact-save" && step.result === "stored",
  );
  const artifactContent = steps.some(
    (step) => step.name === "artifact-open" && step.result === "opened",
  );
  const artifactStored = steps.some(
    (step) => step.name === "artifact-file" && step.result === "stored",
  );
  const resumeReturned = steps.some(
    (step) => step.name === "resume-task" && step.result === "returned",
  );
  const resumeStored = steps.some(
    (step) => step.name === "resume-file" && step.result === "stored",
  );
  const planReviseKept = steps.some(
    (step) => step.name === "revise-plan" && step.result === "stored",
  );
  const reviseStored = steps.some(
    (step) => step.name === "revise-file" && step.result === "stored",
  );
  const watchStored = steps.some(
    (step) => step.name === "watch-file" && step.result === "stored",
  );
  const queueRegistered = steps.some(
    (step) => step.name === "queue-register" && step.result === "queued",
  );
  const queueStored = steps.some(
    (step) => step.name === "queue-file" && step.result === "stored",
  );
  const dispatchIsSeparate = steps.some(
    (step) => step.name === "create-dispatch" && step.result === "separate",
  );
  const squadStored = steps.some(
    (step) => step.name === "squad-file" && step.result === "stored",
  );
  const automationReloaded = steps.some(
    (step) => step.name === "automation-reload" && step.result === "kept",
  );
  const automationStored = steps.some(
    (step) => step.name === "automation-file" && step.result === "stored",
  );
  const automationExecuted = steps.some(
    (step) => step.name === "automation-run" && step.result === "recorded",
  );
  const launchStored = steps.some(
    (step) => step.name === "run-process" && step.result === "stored",
  );
  const stopStored = steps.some(
    (step) => step.name === "run-stop" && step.result === "stored",
  );
  console.log(
    `GUI_ACCEPTANCE create=${performed.create} link=${performed.link} click=${performed.click} trigger=${performed.trigger} execution=false outcome=${executionResult} terminal=${failClosed} custom=${customGraph} reported=${reviewerFailed} evidence=${evidenceText} send-back=${sentBack} run-record=${openedRecord} run-return=${runReturned} run-search=${runFiltered} run-process=${launchStored} run-stop=${stopStored} note=${noteReloaded} note-file=${noteStored} note-gate=${noteGate || "unseen"} reply=${replyReloaded} reply-file=${replyStored} reply-gate=${replyGate || "unseen"} drag=${dragMoved} drag-reload=${dragReloaded} drag-file=${dragStored} join=${joinOrdered} watch=${watchReloaded} watch-restart=${watchRestarted} watch-file=${watchStored} queue-restart=${queueRestarted} note-restart=${noteRestarted} board-note=${boardNoteRestarted} board-reply=${boardReplyRestarted} board-lines=${boardLinesKept} board-cancel=${boardCancelKept} board-file=${boardFileKept} board-unwatch=${boardUnwatchKept} board-rewatch=${boardRewatchKept} board-filter=${boardFilterKept} board-open=${boardOpenKept} board-result-note=${boardResultNoteKept} board-evidence=${boardEvidenceKept} board-return=${boardReturnKept} board-state=${boardStateKept} board-stored-run=${boardStoredRunKept} board-phase=${boardPhaseKept} board-scope=${boardScopeKept} board-squad=${boardSquadKept} board-manual-run=${boardManualRunKept} run-lines=${runLinesKept} artifact=${artifactRecorded} artifact-open=${artifactContent} artifact-file=${artifactStored} resume=${resumeReturned} resume-file=${resumeStored} revise=${planReviseKept} revise-file=${reviseStored} queue=${queueRegistered} queue-file=${queueStored} dispatch=${dispatchIsSeparate} squad=${squadStored} automation=${automationReloaded} automation-file=${automationStored} automation-run=${automationExecuted} model-success=false`,
  );
  exitCode =
    performed.create &&
    performed.link &&
    performed.click &&
    performed.trigger &&
    reviewerFailed &&
    evidenceText === "absent" &&
    sentBack &&
    openedRecord &&
    launchStored &&
    stopStored &&
    runReturned &&
    runFiltered &&
    noteReloaded &&
    noteStored &&
    noteGate === "absent" &&
    replyReloaded &&
    replyStored &&
    replyGate === "absent" &&
    dragMoved &&
    dragReloaded &&
    dragStored &&
    joinOrdered &&
    watchReloaded &&
    watchRestarted &&
    watchStored &&
    queueRestarted &&
    noteRestarted &&
    boardNoteRestarted &&
    boardReplyRestarted &&
    boardLinesKept &&
    boardCancelKept &&
    boardFileKept &&
    boardUnwatchKept &&
    boardRewatchKept &&
    boardFilterKept &&
    boardOpenKept &&
    boardResultNoteKept &&
    boardEvidenceKept &&
    boardReturnKept &&
    boardStateKept &&
    boardStoredRunKept &&
    boardPhaseKept &&
    boardScopeKept &&
    boardSquadKept &&
    boardManualRunKept &&
    runLinesKept &&
    artifactRecorded &&
    artifactContent &&
    artifactStored &&
    resumeReturned &&
    resumeStored &&
    planReviseKept &&
    reviseStored &&
    queueRegistered &&
    queueStored &&
    dispatchIsSeparate &&
    squadStored &&
    automationReloaded &&
    automationStored &&
    automationExecuted
      ? 0
      : 2;
} catch (error) {
  record(
    "drive",
    "error",
    error instanceof Error ? error.message : String(error),
  );
  console.log(
    `GUI_ACCEPTANCE create=false link=false click=false trigger=false`,
  );
  exitCode = 1;
} finally {
  if (session) {
    await wd("DELETE", `/session/${session}`).catch(() => {});
  }
  stopProcess(driver);
  stopProcess(vite);
  if (driverLog.trim()) {
    console.log("---- tauri-driver ----");
    console.log(driverLog.slice(-4000));
  }
  if (viteLog.trim()) {
    console.log("---- vite ----");
    console.log(viteLog.slice(-2000));
  }
}
process.exit(exitCode);
