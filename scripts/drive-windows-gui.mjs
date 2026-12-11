// Drive the debug AgentTerm window through WebDriver.
// Records each UI action. Does not treat a missing control as success.
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const exe = path.resolve("src-tauri/target/debug/agentterm.exe");
const driverBin = process.env.TAURI_DRIVER || "tauri-driver";
const root = path.join(
  process.env.RUNNER_TEMP || process.env.TEMP || ".",
  "agentterm-gui-drive",
);
fs.mkdirSync(path.join(root, "webview"), { recursive: true });
fs.mkdirSync(path.join(root, "localappdata"), { recursive: true });
fs.mkdirSync(path.join(root, "appdata"), { recursive: true });

const env = {
  ...process.env,
  LOCALAPPDATA: path.join(root, "localappdata"),
  APPDATA: path.join(root, "appdata"),
  WEBVIEW2_USER_DATA_FOLDER: path.join(root, "webview"),
};

const steps = [];
function record(name, result, detail = "") {
  const line = `GUI_STEP name=${name} result=${result}${detail ? ` detail=${detail}` : ""}`;
  steps.push({ name, result, detail });
  console.log(line);
}

function sleep(ms) {
  return new Promise((resolve) => setTimeout(resolve, ms));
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

function elementId(json) {
  const value = json?.value;
  if (!value || typeof value !== "object") return null;
  return (
    value["element-6066-11e4-a52e-4f735466cecf"] ||
    value.ELEMENT ||
    Object.values(value)[0] ||
    null
  );
}

async function find(session, using, value) {
  const found = await wd("POST", `/session/${session}/element`, {
    using,
    value,
  });
  return { status: found.status, id: elementId(found.json), body: found.text };
}

async function click(session, id) {
  return wd("POST", `/session/${session}/element/${id}/click`, {});
}

async function pageText(session) {
  const source = await wd("GET", `/session/${session}/source`);
  return source.text || "";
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
  await wd("POST", `/session/${session}/timeouts`, { implicit: 8000 });

  const consoleButton = await find(
    session,
    "xpath",
    "//button[normalize-space()='打开任务控制台']",
  );
  if (!consoleButton.id) {
    record(
      "window",
      "missing-console-button",
      consoleButton.body.slice(0, 400),
    );
    throw new Error("AgentTerm window did not expose 打开任务控制台");
  }
  record("window", "visible");

  const worker = await find(
    session,
    "xpath",
    "//button[.//strong[normalize-space()='执行 Bot']]",
  );
  if (!worker.id) {
    record("click-node", "not-found");
  } else {
    const clicked = await click(session, worker.id);
    const editor = await find(
      session,
      "xpath",
      "//*[@aria-label='Bot 节点属性']",
    );
    record(
      "click-node",
      editor.id ? "selected-canvas-node" : "clicked-without-editor",
      `http=${clicked.status}`,
    );
  }

  await click(session, consoleButton.id);
  record("open-console", "clicked");
  await sleep(1000);
  let source = await pageText(session);

  const enable = await find(
    session,
    "xpath",
    "//button[normalize-space()='启用任务记录']",
  );
  if (enable.id) {
    await click(session, enable.id);
    record("enable-ledger", "clicked");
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

  const addProject = await find(
    session,
    "xpath",
    "//button[normalize-space()='添加项目']",
  );
  if (!addProject.id) {
    record("create-task", "no-add-project");
  } else {
    await click(session, addProject.id);
    record(
      "add-project",
      "native-dialog-requested",
      "folder picker is outside the WebView; this drive does not complete it",
    );
    record(
      "create-task",
      "blocked",
      "保存任务计划 stays disabled until a project exists",
    );
  }

  source = await pageText(session);
  if (source.includes("关联当前会话")) {
    const link = await find(
      session,
      "xpath",
      "//button[normalize-space()='关联当前会话']",
    );
    if (link.id) {
      await click(session, link.id);
      record("link-session", "clicked");
    } else {
      record("link-session", "text-without-button");
    }
  } else {
    record(
      "link-session",
      "not-shown",
      "no running same-project CLI session on this runner",
    );
  }

  source = await pageText(session);
  if (source.includes("开始受控执行")) {
    const trigger = await find(
      session,
      "xpath",
      "//button[contains(normalize-space(),'开始受控执行')]",
    );
    if (trigger.id) {
      await click(session, trigger.id);
      record("trigger", "clicked");
    } else {
      record("trigger", "text-without-button");
    }
  } else {
    record(
      "trigger",
      "not-shown",
      "受控执行 requires a linked running Claude Code session",
    );
  }

  const performed = {
    create: steps.some(
      (step) => step.name === "create-task" && step.result === "saved",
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
  console.log(
    `GUI_ACCEPTANCE create=${performed.create} link=${performed.link} click=${performed.click} trigger=${performed.trigger}`,
  );
  exitCode =
    performed.create && performed.link && performed.click && performed.trigger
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
  driver.kill();
  if (driverLog.trim()) {
    console.log("---- tauri-driver ----");
    console.log(driverLog.slice(-4000));
  }
}
process.exit(exitCode);
