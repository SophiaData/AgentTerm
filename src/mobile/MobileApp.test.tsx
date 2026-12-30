// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import MobileApp from "./MobileApp";
import type { MobileApproval } from "./MobileApprovalView";

const { invokeMock } = vi.hoisted(() => ({
  invokeMock:
    vi.fn<
      (command: string, args?: Record<string, unknown>) => Promise<unknown>
    >(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

type RpcBody = {
  jsonrpc: string;
  id: string;
  method: string;
  params: Record<string, unknown>;
};

type RpcCall = {
  url: string;
  init: RequestInit;
  body: RpcBody;
};

type RpcHandler = (call: RpcCall) => Response | Promise<Response>;

const approval: MobileApproval = {
  requestId: "approval-1",
  sessionId: "session-1",
  prompt: "允许 CLI 读取工作区文件？",
  options: [{ id: "allow", label: "允许" }],
  revision: 7,
};

function jsonResponse(body: unknown, status = 200): Response {
  return {
    ok: status >= 200 && status < 300,
    status,
    json: async () => body,
  } as Response;
}

function rpcResponse(call: RpcCall, result: unknown): Response {
  return jsonResponse({
    jsonrpc: "2.0",
    id: call.body.id,
    result,
  });
}

function installRpcFetch(handler: RpcHandler) {
  const calls: RpcCall[] = [];
  const fetchMock = vi.fn<typeof fetch>();
  fetchMock.mockImplementation(async (input, init) => {
    const requestInit = init ?? {};
    const body = JSON.parse(
      typeof requestInit.body === "string" ? requestInit.body : "{}",
    ) as RpcBody;
    const call = {
      url: String(input),
      init: requestInit,
      body,
    };
    calls.push(call);
    return handler(call);
  });
  vi.stubGlobal("fetch", fetchMock);
  return { calls, fetchMock };
}

function setBrowserEntry(
  endpoint = "https://mobile.example.invalid",
  token = "synthetic-token",
) {
  const fragment = new URLSearchParams({ endpoint, token }).toString();
  window.history.replaceState({}, "", `/?mobile=1#${fragment}`);
}

async function triggerPoll(poll: TimerHandler | undefined) {
  if (typeof poll !== "function") return;
  const callback = poll as () => void;
  await act(async () => {
    callback();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
}

describe("MobileApp browser integration", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    setBrowserEntry();
  });

  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
    delete (
      window as Window & {
        __TAURI_INTERNALS__?: unknown;
      }
    ).__TAURI_INTERNALS__;
    window.history.replaceState({}, "", "/");
  });

  it("loads from the fragment origin and submits allow/deny once with original revisions", async () => {
    const denied: MobileApproval = {
      requestId: "approval-2",
      sessionId: "session-2",
      prompt: "允许 CLI 写入工作区文件？",
      options: [{ id: "continue", label: "继续" }],
      revision: 11,
    };
    let listCalls = 0;
    const { calls } = installRpcFetch((call) => {
      if (call.body.method === "mobile/status") {
        return rpcResponse(call, {
          kind: "MobileStatus",
          value: { paired: true, pending_approvals: 2, revision: 7 },
        });
      }
      if (call.body.method === "acp/permissionList") {
        listCalls += 1;
        return rpcResponse(call, {
          kind: "Approvals",
          value:
            listCalls === 1
              ? [approval, denied]
              : listCalls === 2
                ? [denied]
                : [],
        });
      }
      if (call.body.method === "acp/permissionRespond") {
        const requestId = call.body.params.requestId;
        if (requestId === approval.requestId) {
          expect(call.body.params).toEqual({
            sessionId: "session-1",
            requestId: "approval-1",
            optionId: "allow",
            expectedRevision: 7,
          });
          return rpcResponse(call, {
            kind: "Approval",
            value: {
              requestId: "approval-1",
              sessionId: "session-1",
              optionId: "allow",
              revision: 8,
            },
          });
        }
        expect(call.body.params).toEqual({
          sessionId: "session-2",
          requestId: "approval-2",
          optionId: null,
          expectedRevision: 11,
        });
        return rpcResponse(call, {
          kind: "Approval",
          value: {
            requestId: "approval-2",
            sessionId: "session-2",
            optionId: null,
            revision: 9,
          },
        });
      }
      throw new Error("unexpected method");
    });

    render(<MobileApp />);
    const allowButton = await screen.findByRole("button", { name: "允许" });
    expect(calls[0].url).toBe("https://mobile.example.invalid/rpc");
    expect(calls[0].init.method).toBe("POST");
    expect(calls[0].init.redirect).toBe("error");
    const headers = calls[0].init.headers as Record<string, string>;
    expect(headers.Authorization).toBe("Bearer synthetic-token");
    expect(headers["Content-Type"]).toBe("application/json");
    expect(calls[0].body).toMatchObject({
      jsonrpc: "2.0",
      method: "mobile/status",
      params: {},
    });

    fireEvent.click(allowButton);
    fireEvent.click(allowButton);
    expect(
      await screen.findByText("审批已提交，待处理列表已刷新。"),
    ).toBeTruthy();
    const denyButton = await screen.findByRole("button", { name: "拒绝" });
    fireEvent.click(denyButton);
    fireEvent.click(denyButton);
    await waitFor(() =>
      expect(screen.getByText("审批已提交，待处理列表已刷新。")).toBeTruthy(),
    );
    expect(await screen.findByText("当前没有待处理审批。")).toBeTruthy();
    expect(
      calls.filter((call) => call.body.method === "acp/permissionRespond"),
    ).toHaveLength(2);
    expect(screen.queryByText(/synthetic-token/)).toBeNull();
    expect(screen.queryByText(/mobile\.example\.invalid/)).toBeNull();
  });

  it("makes HTTP 401 pairing unavailable, hides old options and stops automatic requests", async () => {
    const setIntervalMock = vi
      .spyOn(window, "setInterval")
      .mockImplementation(() => 1);
    let statusCalls = 0;
    let listCalls = 0;
    const { calls } = installRpcFetch((call) => {
      if (call.body.method === "mobile/status") {
        statusCalls += 1;
        if (statusCalls === 2) return jsonResponse({}, 401);
        return rpcResponse(call, {
          kind: "MobileStatus",
          value: { paired: true, pending_approvals: 1, revision: 7 },
        });
      }
      if (call.body.method === "acp/permissionList") {
        listCalls += 1;
        return rpcResponse(call, {
          kind: "Approvals",
          value: [approval],
        });
      }
      throw new Error("unexpected method");
    });

    render(<MobileApp />);
    expect(await screen.findByRole("button", { name: "允许" })).toBeTruthy();
    const poll = setIntervalMock.mock.calls[0]?.[0];
    await triggerPoll(poll);
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toBe(
      "移动审批配对不可用，请在桌面重新生成配对链接。",
    );
    expect(alert.textContent).not.toContain("401");
    expect(screen.queryByRole("button", { name: "允许" })).toBeNull();
    const afterError = calls.length;

    await triggerPoll(poll);
    expect(calls).toHaveLength(afterError);
    expect(screen.getByRole("button", { name: "核对连接" })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "核对连接" }));
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "允许" })).toBeTruthy(),
    );
    expect(statusCalls).toBe(3);
    expect(listCalls).toBe(2);
    expect(calls.slice(afterError).map((call) => call.body.method)).toEqual([
      "mobile/status",
      "acp/permissionList",
    ]);

    await triggerPoll(poll);
    expect(calls).toHaveLength(afterError + 2);
  });

  it("reports paired=false as pairing unavailable without listing approvals", async () => {
    const { calls } = installRpcFetch((call) => {
      if (call.body.method === "mobile/status") {
        return rpcResponse(call, {
          kind: "MobileStatus",
          value: { paired: false, pending_approvals: 0, revision: 7 },
        });
      }
      throw new Error("unexpected method");
    });

    render(<MobileApp />);
    expect((await screen.findByRole("alert")).textContent).toBe(
      "移动审批配对不可用，请在桌面重新生成配对链接。",
    );
    expect(calls.map((call) => call.body.method)).toEqual(["mobile/status"]);
    expect(screen.getByRole("button", { name: "核对连接" })).toBeTruthy();
  });

  it("marks a disconnected response uncertain and retry only refreshes without resending", async () => {
    const setIntervalMock = vi
      .spyOn(window, "setInterval")
      .mockImplementation(() => 1);
    let listCalls = 0;
    const { calls } = installRpcFetch((call) => {
      if (call.body.method === "mobile/status") {
        return rpcResponse(call, {
          kind: "MobileStatus",
          value: { paired: true, pending_approvals: 1, revision: 7 },
        });
      }
      if (call.body.method === "acp/permissionList") {
        listCalls += 1;
        return rpcResponse(call, {
          kind: "Approvals",
          value: listCalls === 1 ? [approval] : [],
        });
      }
      if (call.body.method === "acp/permissionRespond") {
        return Promise.reject(
          new Error("synthetic-token https://mobile.example.invalid raw"),
        );
      }
      throw new Error("unexpected method");
    });

    render(<MobileApp />);
    fireEvent.click(await screen.findByRole("button", { name: "允许" }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("审批结果待核实");
    expect(alert.textContent).toContain("请勿重复提交");
    expect(alert.textContent).not.toContain("synthetic-token");
    expect(alert.textContent).not.toContain("mobile.example.invalid");
    expect(screen.queryByRole("button", { name: "允许" })).toBeNull();
    const attempt = calls.filter(
      (call) => call.body.method === "acp/permissionRespond",
    );
    expect(attempt).toHaveLength(1);
    const afterError = calls.length;

    const poll = setIntervalMock.mock.calls[0]?.[0];
    await triggerPoll(poll);
    expect(calls).toHaveLength(afterError);

    fireEvent.click(screen.getByRole("button", { name: "核对连接" }));
    expect(await screen.findByText("当前没有待处理审批。")).toBeTruthy();
    expect(calls.slice(afterError).map((call) => call.body.method)).toEqual([
      "mobile/status",
      "acp/permissionList",
    ]);
    expect(
      calls.filter(
        (call) => call.body.method === "acp/permissionRespond",
      ),
    ).toHaveLength(1);
  });

  it("fails closed when the approval receipt is malformed", async () => {
    const { calls } = installRpcFetch((call) => {
      if (call.body.method === "mobile/status") {
        return rpcResponse(call, {
          kind: "MobileStatus",
          value: { paired: true, pending_approvals: 1, revision: 7 },
        });
      }
      if (call.body.method === "acp/permissionList") {
        return rpcResponse(call, {
          kind: "Approvals",
          value: [approval],
        });
      }
      if (call.body.method === "acp/permissionRespond") {
        return rpcResponse(call, {
          kind: "Approval",
          value: {
            requestId: "approval-1",
            sessionId: "session-1",
            optionId: "allow",
            revision: 0,
          },
        });
      }
      throw new Error("unexpected method");
    });

    render(<MobileApp />);
    fireEvent.click(await screen.findByRole("button", { name: "允许" }));
    expect((await screen.findByRole("alert")).textContent).toContain(
      "审批结果待核实",
    );
    expect(screen.queryByText("审批已提交，待处理列表已刷新。")).toBeNull();
    expect(
      calls.filter((call) => call.body.method === "acp/permissionRespond"),
    ).toHaveLength(1);
  });

  it("treats envelopes with both result and error as invalid responses", async () => {
    const { calls } = installRpcFetch((call) => {
      if (call.body.method === "mobile/status") {
        return rpcResponse(call, {
          kind: "MobileStatus",
          value: { paired: true, pending_approvals: 1, revision: 7 },
        });
      }
      if (call.body.method === "acp/permissionList") {
        return rpcResponse(call, {
          kind: "Approvals",
          value: [approval],
        });
      }
      if (call.body.method === "acp/permissionRespond") {
        return jsonResponse({
          jsonrpc: "2.0",
          id: call.body.id,
          result: {
            kind: "Approval",
            value: {
              requestId: "approval-1",
              sessionId: "session-1",
              optionId: "allow",
              revision: 8,
            },
          },
          error: {
            code: "STALE_REVISION",
            message: "synthetic raw error",
            retryable: false,
          },
        });
      }
      throw new Error("unexpected method");
    });

    render(<MobileApp />);
    fireEvent.click(await screen.findByRole("button", { name: "允许" }));
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("审批结果待核实");
    expect(alert.textContent).not.toContain("审批未提交");
    expect(alert.textContent).not.toContain("synthetic raw error");
    expect(screen.queryByText("审批已提交，待处理列表已刷新。")).toBeNull();
    expect(
      calls.filter((call) => call.body.method === "acp/permissionRespond"),
    ).toHaveLength(1);
  });

  it("keeps the Tauri daemon_rpc path without browser fetch", async () => {
    (
      window as Window & {
        __TAURI_INTERNALS__?: unknown;
      }
    ).__TAURI_INTERNALS__ = {};
    const fetchMock = vi.fn<typeof fetch>();
    vi.stubGlobal("fetch", fetchMock);
    invokeMock.mockImplementation(async (command, args) => {
      expect(command).toBe("daemon_rpc");
      if (args?.method === "mobile/status") {
        return {
          kind: "MobileStatus",
          value: { paired: true, pending_approvals: 1, revision: 7 },
        };
      }
      if (args?.method === "acp/permissionList") {
        return { kind: "Approvals", value: [approval] };
      }
      throw new Error("unexpected method");
    });

    render(<MobileApp />);
    expect(await screen.findByRole("button", { name: "允许" })).toBeTruthy();
    expect(fetchMock).not.toHaveBeenCalled();
    expect(invokeMock).toHaveBeenNthCalledWith(1, "daemon_rpc", {
      method: "mobile/status",
      params: {},
    });
    expect(invokeMock).toHaveBeenNthCalledWith(2, "daemon_rpc", {
      method: "acp/permissionList",
      params: {},
    });
  });
});
