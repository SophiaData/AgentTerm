import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { resolve } from "node:path";

const probe = process.argv[2];
if (!probe) {
  process.stderr.write("Playwright probe directory is required\n");
  process.exit(1);
}
const config = JSON.parse(readFileSync(0, "utf8"));
const require = createRequire(resolve(probe, "package.json"));
const { chromium } = require("playwright");
const secrets = new Set();
const pairTokens = [];
const pairingLinks = [];

function rememberSecret(value) {
  if (typeof value !== "string" || value.length === 0) return;
  secrets.add(value);
  secrets.add(encodeURIComponent(value));
}

function redact(value) {
  let text = String(value);
  for (const secret of secrets) {
    text = text.split(secret).join("[redacted]");
  }
  return text
    .replace(
      /https?:\/\/[^\s"'`]+[?&]mobile=1#[^\s"'`]*/gi,
      "[redacted-pairing-link]",
    )
    .replace(/#endpoint=[^\s"'`]*/gi, "#[redacted-pairing-link]")
    .replace(/Bearer\s+[^\s"'`]+/gi, "Bearer [redacted]")
    .replace(/([?&#]token=)[^&\s"'`]+/gi, "$1[redacted]");
}

function safeError(error) {
  return redact(error instanceof Error ? error.message : String(error));
}

function wait(ms) {
  return new Promise((done) => setTimeout(done, ms));
}

async function waitUntil(check, label, timeout = 6000) {
  const deadline = Date.now() + timeout;
  for (;;) {
    if (await check()) return;
    if (Date.now() >= deadline) {
      throw new Error(`timed out waiting for ${label}`);
    }
    await wait(50);
  }
}

let adminSequence = 0;

async function adminCall(method, params = {}) {
  const response = await fetch(`${config.adminEndpoint}/rpc`, {
    method: "POST",
    headers: {
      Authorization: `Bearer ${config.adminToken}`,
      "Content-Type": "application/json",
    },
    body: JSON.stringify({
      jsonrpc: "2.0",
      id: `browser-admin-${++adminSequence}`,
      method,
      params,
    }),
  });
  assert.equal(
    response.status,
    200,
    `admin ${method} returned HTTP ${response.status}`,
  );
  const payload = await response.json();
  assert.equal("error" in payload, false, `admin ${method} returned an error`);
  return payload.result.value;
}

function mobileLink(endpoint, token) {
  const fragment = new URLSearchParams({ endpoint, token }).toString();
  return `${endpoint}/?mobile=1#${fragment}`;
}

async function newPairing(endpoint) {
  const token = await adminCall("mobile/pairingCreate");
  assert.equal(typeof token, "string", "mobile pairing token is missing");
  assert.ok(token.length > 0, "mobile pairing token is empty");
  pairTokens.push(token);
  const link = mobileLink(endpoint, token);
  pairingLinks.push(link);
  rememberSecret(link);
  rememberSecret(token);
  return link;
}

function trackRpc(page) {
  const calls = [];
  page.on("request", (request) => {
    if (request.method() !== "POST" || !request.url().endsWith("/rpc")) {
      return;
    }
    let body;
    try {
      body = request.postDataJSON();
    } catch {
      return;
    }
    if (
      !body ||
      body.jsonrpc !== "2.0" ||
      typeof body.id !== "string" ||
      typeof body.method !== "string"
    ) {
      return;
    }
    calls.push({
      id: body.id,
      method: body.method,
      params: body.params,
      response: null,
      settled: false,
      status: null,
    });
  });
  page.on("response", (response) => {
    const request = response.request();
    if (request.method() !== "POST" || !request.url().endsWith("/rpc")) {
      return;
    }
    let body;
    try {
      body = request.postDataJSON();
    } catch {
      return;
    }
    const entry = calls.find(
      (call) =>
        call.id === body.id &&
        call.method === body.method &&
        call.response === null,
    );
    if (!entry) return;
    entry.response = (async () => {
      let payload = null;
      const status = response.status();
      try {
        payload = await response.json();
      } catch {
        payload = null;
      }
      entry.status = status;
      entry.settled = true;
      return { status, payload };
    })();
  });
  return calls;
}

async function responseOf(call, timeout = 5000) {
  const deadline = Date.now() + timeout;
  while (call.response === null) {
    if (Date.now() >= deadline) {
      throw new Error(`missing RPC response for ${call.method}`);
    }
    await wait(25);
  }
  return call.response;
}

function respondsFor(calls, requestId) {
  return calls.filter(
    (call) =>
      call.method === "acp/permissionRespond" &&
      call.params &&
      call.params.requestId === requestId,
  );
}

function listCalls(calls) {
  return calls.filter((call) => call.method === "acp/permissionList");
}

async function submitApproval(button, calls, requestId, doubleClick) {
  await button.waitFor({ state: "visible" });
  const completedLists = listCalls(calls).length;
  await waitUntil(
    async () => {
      const lists = listCalls(calls);
      const latest = lists.at(-1);
      return (
        lists.length > completedLists &&
        latest?.settled === true &&
        latest.status === 200 &&
        calls.every((call) => call.settled) &&
        (await button.isEnabled())
      );
    },
    `completed list refresh before ${requestId}`,
  );
  if (doubleClick) {
    await button.evaluate((element) => {
      if (element.disabled) {
        throw new Error("approval button became disabled before click");
      }
      element.click();
      element.click();
    });
  } else {
    await button.click();
  }
  try {
    await waitUntil(
      () => respondsFor(calls, requestId).length > 0,
      `approval submission for ${requestId}`,
    );
  } catch {
    const observed = calls
      .map((call) => `${call.method}:${call.status ?? "pending"}`)
      .join(", ");
    throw new Error(
      `approval submission for ${requestId} was not observed (${observed})`,
    );
  }
  return respondsFor(calls, requestId)[0];
}

async function assertNoSecrets(page) {
  const text = await page.locator("body").innerText();
  const html = await page.content();
  for (const value of [config.adminToken, ...pairTokens, ...pairingLinks]) {
    assert.equal(
      text.includes(value),
      false,
      "credential appeared in rendered text",
    );
    assert.equal(html.includes(value), false, "credential appeared in the DOM");
  }
  assert.equal(
    text.includes("Bearer "),
    false,
    "authorization header appeared in text",
  );
}

async function main() {
  rememberSecret(config.adminToken);
  const endpoint = await adminCall("mobile/endpoint");
  assert.equal(typeof endpoint, "string", "mobile endpoint is missing");
  assert.match(endpoint, /^https:\/\//, "mobile endpoint must use HTTPS");

  const allowPrompt = "允许移动端读取配置？";
  const denyPrompt = "确认拒绝写入工作区？";
  const allowRequestId = "browser-approval-allow";
  const denyRequestId = "browser-approval-deny";
  await adminCall("session/register", { id: "browser-allow", toolId: "codex" });
  await adminCall("session/register", { id: "browser-deny", toolId: "codex" });
  await adminCall("acp/permissionSync", {
    sessionId: "browser-allow",
    requestId: allowRequestId,
    prompt: allowPrompt,
    revision: 4,
    options: [{ id: "allow", label: "允许" }],
  });
  await adminCall("acp/permissionSync", {
    sessionId: "browser-deny",
    requestId: denyRequestId,
    prompt: denyPrompt,
    revision: 9,
    options: [{ id: "proceed", label: "继续" }],
  });
  const listed = await adminCall("acp/permissionList");
  const allowEntry = listed.find((item) => item.requestId === allowRequestId);
  const denyEntry = listed.find((item) => item.requestId === denyRequestId);
  assert.ok(allowEntry, "allow approval was not listed");
  assert.ok(denyEntry, "deny approval was not listed");
  const allowRevision = allowEntry.revision;
  const denyRevision = denyEntry.revision;
  assert.equal(allowRevision, 4);
  assert.equal(denyRevision, 9);
  const initialStatus = await adminCall("mobile/status");
  assert.equal(initialStatus.pending_approvals, 2);

  let browser;
  try {
    browser = await chromium.launch({ headless: true });
    const context = await browser.newContext({
      viewport: { width: 390, height: 844 },
      deviceScaleFactor: 2,
      isMobile: true,
      hasTouch: true,
      locale: "zh-CN",
      ignoreHTTPSErrors: true,
    });
    const page = await context.newPage();
    page.setDefaultTimeout(8000);
    const calls = trackRpc(page);
    await page.goto(await newPairing(endpoint), {
      waitUntil: "domcontentloaded",
    });
    await page.getByRole("heading", { name: "待处理审批" }).waitFor();
    await page.getByText(allowPrompt, { exact: true }).waitFor();
    await page.getByText(denyPrompt, { exact: true }).waitFor();
    assert.deepEqual(page.viewportSize(), { width: 390, height: 844 });
    const statusLine = page.getByText(/连接已核实 · 待审批 \d+ · 修订 \d+/);
    await waitUntil(
      async () =>
        (await statusLine.innerText()).includes(
          `连接已核实 · 待审批 2 · 修订 ${initialStatus.revision}`,
        ),
      "initial mobile status",
    );
    await assertNoSecrets(page);

    const allowButton = page.getByRole("button", { name: "允许", exact: true });
    const allowCall = await submitApproval(
      allowButton,
      calls,
      allowRequestId,
      true,
    );
    assert.deepEqual(allowCall.params, {
      sessionId: "browser-allow",
      requestId: allowRequestId,
      optionId: "allow",
      expectedRevision: allowRevision,
    });
    await page
      .getByText("审批已提交，待处理列表已刷新。", { exact: true })
      .waitFor();
    await page
      .getByText(allowPrompt, { exact: true })
      .waitFor({ state: "detached" });
    assert.equal(respondsFor(calls, allowRequestId).length, 1);
    const allowResponse = await responseOf(allowCall);
    assert.equal(allowResponse.status, 200);
    const allowResult = allowResponse.payload.result;
    assert.equal(allowResult.kind, "Approval");
    assert.equal(allowResult.value.requestId, allowRequestId);
    assert.equal(allowResult.value.sessionId, "browser-allow");
    assert.equal(allowResult.value.optionId, "allow");
    assert.ok(
      Number.isSafeInteger(allowResult.value.revision) &&
        allowResult.value.revision > 0,
    );
    const allowReceipts = await adminCall("acp/drainPermissionResponses", {
      sessionId: "browser-allow",
    });
    assert.equal(allowReceipts.length, 1);
    assert.equal(allowReceipts[0].requestId, allowRequestId);
    assert.equal(allowReceipts[0].sessionId, "browser-allow");
    assert.equal(allowReceipts[0].optionId, "allow");
    assert.equal(allowReceipts[0].revision, allowResult.value.revision);
    const listAfterAllow = await adminCall("acp/permissionList");
    assert.deepEqual(
      listAfterAllow.map((item) => item.requestId),
      [denyRequestId],
    );
    const statusAfterAllow = await adminCall("mobile/status");
    assert.equal(statusAfterAllow.pending_approvals, 1);
    assert.equal(statusAfterAllow.revision, allowReceipts[0].revision);
    await waitUntil(
      async () =>
        (await statusLine.innerText()).includes(
          `待审批 1 · 修订 ${statusAfterAllow.revision}`,
        ),
      "status after allow",
    );

    const denyButton = page.getByRole("button", { name: "拒绝", exact: true });
    const denyCall = await submitApproval(
      denyButton,
      calls,
      denyRequestId,
      false,
    );
    assert.equal(Object.hasOwn(denyCall.params, "optionId"), true);
    assert.deepEqual(denyCall.params, {
      sessionId: "browser-deny",
      requestId: denyRequestId,
      optionId: null,
      expectedRevision: denyRevision,
    });
    await page.getByText("当前没有待处理审批。", { exact: true }).waitFor();
    await page
      .getByText(denyPrompt, { exact: true })
      .waitFor({ state: "detached" });
    assert.equal(respondsFor(calls, denyRequestId).length, 1);
    const denyResponse = await responseOf(denyCall);
    assert.equal(denyResponse.status, 200);
    const denyResult = denyResponse.payload.result;
    assert.equal(denyResult.kind, "Approval");
    assert.equal(denyResult.value.requestId, denyRequestId);
    assert.equal(denyResult.value.sessionId, "browser-deny");
    assert.equal(denyResult.value.optionId, null);
    assert.ok(denyResult.value.revision > 0);
    const denyReceipts = await adminCall("acp/drainPermissionResponses", {
      sessionId: "browser-deny",
    });
    assert.equal(denyReceipts.length, 1);
    assert.equal(denyReceipts[0].requestId, denyRequestId);
    assert.equal(denyReceipts[0].sessionId, "browser-deny");
    assert.equal(denyReceipts[0].optionId, null);
    assert.equal(denyReceipts[0].revision, denyResult.value.revision);
    assert.deepEqual(await adminCall("acp/permissionList"), []);
    const statusAfterDeny = await adminCall("mobile/status");
    assert.equal(statusAfterDeny.pending_approvals, 0);
    assert.equal(statusAfterDeny.revision, denyReceipts[0].revision);
    await waitUntil(
      async () =>
        (await statusLine.innerText()).includes(
          `待审批 0 · 修订 ${statusAfterDeny.revision}`,
        ),
      "status after deny",
    );
    assert.equal(
      await page.getByRole("button", { name: "允许", exact: true }).count(),
      0,
    );
    assert.equal(
      await page.getByRole("button", { name: "拒绝", exact: true }).count(),
      0,
    );
    await assertNoSecrets(page);
    console.log("Mobile browser: allow and deny verified");

    const revokePrompt = "撤销配对前：允许读取配置？";
    const revokeRequestId = "browser-approval-revoke";
    await adminCall("session/register", {
      id: "browser-revoke",
      toolId: "codex",
    });
    await adminCall("acp/permissionSync", {
      sessionId: "browser-revoke",
      requestId: revokeRequestId,
      prompt: revokePrompt,
      revision: 6,
      options: [{ id: "allow", label: "允许" }],
    });
    await page
      .getByText(revokePrompt, { exact: true })
      .waitFor({ timeout: 6000 });
    const revokeButton = page.getByRole("button", {
      name: "允许",
      exact: true,
    });
    await waitUntil(
      () => revokeButton.isEnabled(),
      "revocation approval button",
    );
    await adminCall("mobile/pairingRevoke");
    const alert = page.getByRole("alert");
    await alert.waitFor({ state: "visible", timeout: 6000 });
    assert.equal(
      await alert.innerText(),
      "移动审批配对不可用，请在桌面重新生成配对链接。",
    );
    await page
      .getByText(revokePrompt, { exact: true })
      .waitFor({ state: "detached" });
    assert.equal(
      await page.getByRole("button", { name: "允许", exact: true }).count(),
      0,
    );
    assert.equal(
      await page.getByRole("button", { name: "拒绝", exact: true }).count(),
      0,
    );
    assert.equal(await page.getByText(/连接已核实 · 待审批/).count(), 0);
    await page.getByRole("button", { name: "核对连接", exact: true }).waitFor();
    const callsAfterRevoke = calls.length;
    await page.waitForTimeout(2500);
    assert.equal(
      calls.length,
      callsAfterRevoke,
      "automatic requests must stop after revocation",
    );
    assert.equal(respondsFor(calls, revokeRequestId).length, 0);
    const revokedStatus = await adminCall("mobile/status");
    assert.equal(revokedStatus.paired, false);
    assert.deepEqual(
      (await adminCall("acp/permissionList")).map((item) => item.requestId),
      [revokeRequestId],
    );
    await page.getByRole("button", { name: "核对连接", exact: true }).click();
    await waitUntil(
      () => calls.length > callsAfterRevoke,
      "manual status request after revocation",
    );
    await wait(300);
    const manualCalls = calls.slice(callsAfterRevoke);
    assert.deepEqual(
      manualCalls.map((call) => call.method),
      ["mobile/status"],
    );
    const manualResponse = await responseOf(manualCalls[0]);
    assert.equal(manualResponse.status, 401);
    assert.equal(
      await alert.innerText(),
      "移动审批配对不可用，请在桌面重新生成配对链接。",
    );
    assert.equal(
      await page.getByRole("button", { name: "允许", exact: true }).count(),
      0,
    );
    assert.equal((await adminCall("acp/permissionList")).length, 1);
    await assertNoSecrets(page);
    console.log("Mobile browser: revocation hides options and stops polling");
    await page.close();

    await adminCall("acp/permissionClear", { sessionId: "browser-revoke" });
    assert.deepEqual(await adminCall("acp/permissionList"), []);
    const disconnectPrompt = "响应中断验证：允许读取配置？";
    const disconnectRequestId = "browser-approval-disconnect";
    await adminCall("session/register", {
      id: "browser-disconnect",
      toolId: "codex",
    });
    await adminCall("acp/permissionSync", {
      sessionId: "browser-disconnect",
      requestId: disconnectRequestId,
      prompt: disconnectPrompt,
      revision: 12,
      options: [{ id: "allow", label: "允许" }],
    });
    const disconnectListed = await adminCall("acp/permissionList");
    const disconnectEntry = disconnectListed.find(
      (item) => item.requestId === disconnectRequestId,
    );
    assert.ok(disconnectEntry, "disconnect approval was not listed");
    const disconnectRevision = disconnectEntry.revision;
    assert.equal(disconnectRevision, 12);
    const secondPage = await context.newPage();
    secondPage.setDefaultTimeout(8000);
    const secondCalls = trackRpc(secondPage);
    await secondPage.goto(await newPairing(endpoint), {
      waitUntil: "domcontentloaded",
    });
    await secondPage.getByText(disconnectPrompt, { exact: true }).waitFor();
    const disconnectButton = secondPage.getByRole("button", {
      name: "允许",
      exact: true,
    });
    await waitUntil(
      () => disconnectButton.isEnabled(),
      "disconnect approval button",
    );
    let intercepted = 0;
    let interceptedStatus = null;
    let interceptedError = null;
    await secondPage.route("**/rpc", async (route) => {
      const request = route.request();
      let body = null;
      if (request.method() === "POST") {
        try {
          body = request.postDataJSON();
        } catch {
          body = null;
        }
      }
      if (body && body.method === "acp/permissionRespond") {
        intercepted += 1;
        try {
          const fetched = await route.fetch();
          interceptedStatus = fetched.status();
        } catch (error) {
          interceptedError = error;
        }
        await route.abort("failed").catch(() => {});
        return;
      }
      await route.continue().catch(() => {});
    });
    const disconnectCall = await submitApproval(
      disconnectButton,
      secondCalls,
      disconnectRequestId,
      false,
    );
    assert.deepEqual(disconnectCall.params, {
      sessionId: "browser-disconnect",
      requestId: disconnectRequestId,
      optionId: "allow",
      expectedRevision: disconnectRevision,
    });
    const disconnectAlert = secondPage.getByRole("alert");
    await disconnectAlert.waitFor({ state: "visible", timeout: 6000 });
    assert.equal(
      await disconnectAlert.innerText(),
      "审批结果待核实，已停止自动请求；请核对原会话后手动刷新，请勿重复提交。",
    );
    await secondPage
      .getByText(disconnectPrompt, { exact: true })
      .waitFor({ state: "detached" });
    assert.equal(
      await secondPage
        .getByRole("button", { name: "允许", exact: true })
        .count(),
      0,
    );
    assert.equal(await secondPage.getByText(/连接已核实 · 待审批/).count(), 0);
    assert.equal(intercepted, 1);
    assert.equal(interceptedError, null, "intercepted respond failed");
    assert.equal(interceptedStatus, 200);
    const disconnectResponds = respondsFor(secondCalls, disconnectRequestId);
    assert.equal(disconnectResponds.length, 1);
    const disconnectReceipts = await adminCall("acp/drainPermissionResponses", {
      sessionId: "browser-disconnect",
    });
    assert.equal(disconnectReceipts.length, 1);
    assert.equal(disconnectReceipts[0].requestId, disconnectRequestId);
    assert.equal(disconnectReceipts[0].sessionId, "browser-disconnect");
    assert.equal(disconnectReceipts[0].optionId, "allow");
    assert.ok(disconnectReceipts[0].revision > 0);
    assert.deepEqual(await adminCall("acp/permissionList"), []);
    const statusAfterDisconnect = await adminCall("mobile/status");
    assert.equal(statusAfterDisconnect.pending_approvals, 0);
    assert.equal(
      statusAfterDisconnect.revision,
      disconnectReceipts[0].revision,
    );
    const callsAfterUncertain = secondCalls.length;
    await secondPage.waitForTimeout(2500);
    assert.equal(
      secondCalls.length,
      callsAfterUncertain,
      "no automatic retry after an uncertain response",
    );
    assert.equal(respondsFor(secondCalls, disconnectRequestId).length, 1);
    assert.deepEqual(
      await adminCall("acp/drainPermissionResponses", {
        sessionId: "browser-disconnect",
      }),
      [],
    );
    await secondPage.unroute("**/rpc");
    await secondPage
      .getByRole("button", { name: "核对连接", exact: true })
      .click();
    await secondPage
      .getByText("当前没有待处理审批。", { exact: true })
      .waitFor({ timeout: 6000 });
    await secondPage
      .getByText("连接已核实，待处理列表已刷新。", { exact: true })
      .waitFor();
    assert.equal(respondsFor(secondCalls, disconnectRequestId).length, 1);
    assert.deepEqual(await adminCall("acp/permissionList"), []);
    await assertNoSecrets(secondPage);
    console.log("Mobile browser: interrupted response stays uncertain");
    await adminCall("mobile/pairingRevoke");
  } finally {
    await browser?.close();
  }
}

main().catch((error) => {
  process.stderr.write(
    `Mobile browser acceptance failed: ${safeError(error)}\n`,
  );
  process.exitCode = 1;
});
