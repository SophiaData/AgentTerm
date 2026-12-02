// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useProjects } from "./useProjects";

const invoke = vi.hoisted(() =>
  vi.fn<(name: string, args?: object) => Promise<unknown>>(),
);
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
beforeEach(() => {
  invoke.mockReset();
});
afterEach(cleanup);

const a = { id: "fixture-a", name: "工作", path: "E:/fixture/a" };
const b = { id: "fixture-b", name: "工作", path: "E:/fixture/b" };
const source = [a, b];
const frozen = (project: typeof a, generation = 1) => ({
  project,
  registrationId: generation.toString(16).padStart(64, "0"),
  version: (generation + 9).toString(16).padStart(64, "0"),
});
const get = "get_project_context";
const remove = "remove_project_registration";
const writes = () =>
  invoke.mock.calls.filter(
    ([name]) => name === remove || name === "remove_project",
  );
function deferred() {
  let resolve!: (receipt: unknown) => void;
  const promise = new Promise<unknown>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}
async function start() {
  invoke.mockResolvedValueOnce(source);
  const { result } = renderHook(() => useProjects());
  await waitFor(() => expect(result.current.loading).toBe(false));
  return result;
}

it("确认仅在冻结身份成功后可用，双击只按原登记及资料版本移除一次并读回列表", async () => {
  const h = await start();
  const registration = frozen(a);
  const pending = deferred();
  invoke.mockReturnValueOnce(pending.promise);
  act(() => {
    void h.current.requestRemove(a.id);
  });
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith(get, { projectId: a.id }),
  );
  expect(h.current.pendingRemoval).toBeNull();
  await act(async () => h.current.confirmRemove());
  expect(writes()).toHaveLength(0);
  await act(async () => pending.resolve(registration));
  expect(h.current.pendingRemoval).toEqual(a);
  const confirm = h.current.confirmRemove;
  invoke.mockResolvedValueOnce(a).mockResolvedValueOnce([b]);
  await act(async () => {
    await Promise.all([confirm(), confirm()]);
  });
  expect(writes()).toEqual([
    [
      remove,
      {
        projectId: a.id,
        expectedRegistrationId: registration.registrationId,
        expectedVersion: registration.version,
        confirmed: true,
      },
    ],
  ]);
  expect(h.current.projects).toEqual([b]);
  expect(h.current.pendingRemoval).toBeNull();
});

it("取消或同名项目切换后，迟到的登记读取和旧按钮不改变新确认", async () => {
  const h = await start();
  const old = deferred();
  invoke.mockReturnValueOnce(old.promise);
  act(() => {
    void h.current.requestRemove(a.id);
  });
  await waitFor(() =>
    expect(invoke).toHaveBeenCalledWith(get, { projectId: a.id }),
  );
  invoke.mockResolvedValueOnce(frozen(b, 2));
  await act(async () => h.current.requestRemove(b.id));
  const confirmB = h.current.confirmRemove;
  await act(async () => old.resolve(frozen(a)));
  expect(h.current.pendingRemoval).toEqual(b);
  act(() => h.current.cancelRemove());
  invoke.mockResolvedValueOnce(frozen(b, 3));
  await act(async () => h.current.requestRemove(b.id));
  await act(async () => confirmB());
  expect(writes()).toHaveLength(0);
  expect(h.current.pendingRemoval).toEqual(b);
});

it("已发出的移除在切换后读回全表，后到回执保留新对话框", async () => {
  const h = await start();
  invoke.mockResolvedValueOnce(frozen(a));
  await act(async () => h.current.requestRemove(a.id));
  const write = deferred();
  invoke.mockReturnValueOnce(write.promise);
  act(() => {
    void h.current.confirmRemove();
  });
  await waitFor(() => expect(writes()).toHaveLength(1));
  invoke.mockResolvedValueOnce(frozen(b, 2));
  await act(async () => h.current.requestRemove(b.id));
  invoke.mockResolvedValueOnce([b]);
  await act(async () => write.resolve(a));
  expect(h.current.pendingRemoval).toEqual(b);
  expect(h.current.projects).toEqual([b]);
  expect(h.current.busy).toBe(false);
  expect(h.current.error).toBeNull();
});

it("同目录重新登记遇到冲突时保留列表，下一次必须取得新登记确认", async () => {
  const h = await start();
  const original = frozen(a);
  const replacement = frozen(a, 2);
  invoke.mockResolvedValueOnce(original);
  await act(async () => h.current.requestRemove(a.id));
  const stale = h.current.confirmRemove;
  invoke
    .mockRejectedValueOnce("项目资料版本已变化")
    .mockResolvedValueOnce(source);
  await act(async () => stale());
  expect(h.current.projects).toEqual(source);
  expect(h.current.error).toContain("版本");
  expect(h.current.pendingRemoval).toBeNull();
  invoke.mockResolvedValueOnce(replacement);
  await act(async () => h.current.requestRemove(a.id));
  await act(async () => stale());
  expect(writes()).toHaveLength(1);
  invoke.mockResolvedValueOnce(a).mockResolvedValueOnce([b]);
  await act(async () => h.current.confirmRemove());
  expect(writes().map(([, args]) => args)).toEqual(
    [original, replacement].map((snap) => ({
      projectId: a.id,
      expectedRegistrationId: snap.registrationId,
      expectedVersion: snap.version,
      confirmed: true,
    })),
  );
});

it("错误项目或缺少版本的回执不能打开确认，丢失写回执只读回列表", async () => {
  const h = await start();
  for (const receipt of [frozen(b), { ...frozen(a), version: "" }]) {
    invoke.mockResolvedValueOnce(receipt);
    await act(async () => h.current.requestRemove(a.id));
    expect(h.current.pendingRemoval).toBeNull();
    await act(async () => h.current.confirmRemove());
  }
  expect(writes()).toHaveLength(0);
  invoke.mockResolvedValueOnce(frozen(a));
  await act(async () => h.current.requestRemove(a.id));
  invoke.mockResolvedValueOnce(null).mockResolvedValueOnce([b]);
  await act(async () => h.current.confirmRemove());
  expect(h.current.projects).toEqual([b]);
  expect(writes()).toHaveLength(1);
  expect(h.current.error).toContain("回执");
  expect(h.current.pendingRemoval).toBeNull();
});
