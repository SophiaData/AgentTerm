// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import TeamWorkspaceSquads from "./TeamWorkspaceSquads";
import type { ToolStatus } from "./tools/types";

type Draft = {
  id: string;
  name: string;
  memberToolIds: string[];
  leadToolId: string;
};
type Args = {
  draft?: Draft;
  expectedRevision?: number | null;
  id?: string;
  confirmed?: boolean;
};
type Row = Draft & { revision: number };
const bridge = vi.hoisted(() =>
  vi.fn<(cmd: string, args?: Args) => Promise<unknown>>(),
);
vi.mock("@tauri-apps/api/core", () => ({ invoke: bridge }));
const tools: ToolStatus[] = [
  {
    id: "codex",
    name: "Codex",
    state: { kind: "installed", path: "example/codex", version: null },
  },
  {
    id: "dsh",
    name: "DSH",
    state: { kind: "installed", path: "example/dsh", version: null },
  },
  { id: "agy", name: "Agy", state: { kind: "missing" } },
];
const sample: Row = {
  id: "squad-00000000-0000-4000-8000-000000000001",
  name: "一队",
  memberToolIds: ["codex", "dsh"],
  leadToolId: "codex",
  revision: 1,
};
const defaults = { active: true, tools, loadingTools: false, toolsError: null };
let rows: Row[];
let revision: number;

async function native(command: string, args?: Args) {
  if (command === "save_local_squad" && args?.draft) {
    const saved = rows.find((row) => row.id === args.draft?.id);
    if ((saved?.revision ?? null) !== args.expectedRevision)
      throw new Error("请重新读取后核对");
    const updated = { ...args.draft, revision: (saved?.revision ?? 0) + 1 };
    rows = [...rows.filter((row) => row !== saved), updated];
    revision++;
  } else if (command === "dissolve_local_squad" && args?.confirmed) {
    const saved = rows.find((row) => row.id === args.id);
    if (!saved || saved.revision !== args.expectedRevision)
      throw new Error("请重新读取后核对");
    rows = rows.filter((row) => row !== saved);
    revision++;
  } else if (command !== "list_local_squads")
    throw new Error(`Unexpected command ${command}`);
  return structuredClone({ revision, squads: rows });
}
beforeEach(() => {
  rows = [];
  revision = 0;
  bridge.mockReset().mockImplementation(native);
});
afterEach(cleanup);

function button(name: string) {
  return screen.getByRole<HTMLButtonElement>("button", { name });
}
function field() {
  return screen.getByRole<HTMLInputElement>("textbox", { name: "小队名称" });
}
function member(name: RegExp) {
  return screen.getByRole<HTMLInputElement>("checkbox", { name });
}
function lead() {
  return screen.getByRole<HTMLSelectElement>("combobox", { name: "负责人" });
}
async function createDraft() {
  await screen.findByText("暂无小队");
  fireEvent.click(button("新建小队"));
  fireEvent.change(field(), { target: { value: "  值班组  " } });
  fireEvent.click(member(/Codex/));
}
function detail() {
  return screen.getByRole("complementary", { name: "小队详情" });
}

it("persists an explicit tool roster and leader, edits the same id, and reads it on reopening", async () => {
  const mounted = render(<TeamWorkspaceSquads {...defaults} />);
  await createDraft();
  expect(button("保存小队").disabled).toBe(true);
  expect(member(/Agy/).disabled).toBe(true);
  fireEvent.click(member(/DSH/));
  fireEvent.change(lead(), { target: { value: "dsh" } });
  fireEvent.click(button("保存小队"));
  await screen.findByRole("heading", { name: "值班组" });
  expect(rows).toHaveLength(1);
  const id = rows[0].id;
  expect(bridge).toHaveBeenCalledWith("save_local_squad", {
    draft: {
      id,
      name: "值班组",
      memberToolIds: ["codex", "dsh"],
      leadToolId: "dsh",
    },
    expectedRevision: null,
  });
  fireEvent.click(button("编辑小队"));
  fireEvent.change(field(), { target: { value: "复核小队" } });
  fireEvent.click(member(/DSH/));
  expect(lead().value).toBe("");
  expect(button("保存小队").disabled).toBe(true);
  fireEvent.change(lead(), { target: { value: "codex" } });
  fireEvent.click(button("保存小队"));
  await screen.findByRole("heading", { name: "复核小队" });
  expect(rows).toEqual([
    {
      id,
      name: "复核小队",
      leadToolId: "codex",
      memberToolIds: ["codex"],
      revision: 2,
    },
  ]);
  expect(bridge).toHaveBeenLastCalledWith(
    "save_local_squad",
    expect.objectContaining({ expectedRevision: 1 }),
  );
  mounted.unmount();
  render(<TeamWorkspaceSquads {...defaults} />);
  await screen.findByRole("heading", { name: "复核小队" });
  expect(bridge).toHaveBeenLastCalledWith("list_local_squads");
  expect(
    within(detail()).getByText("负责人").nextElementSibling?.textContent,
  ).toBe("Codex");
  expect(within(detail()).getAllByRole("listitem")).toHaveLength(1);
});

it("requires a second explicit action for the named squad and leaves platform actions to Multica", async () => {
  rows = [
    sample,
    {
      ...sample,
      id: "squad-00000000-0000-4000-8000-000000000002",
      name: "二队",
    },
  ];
  revision = 2;
  render(<TeamWorkspaceSquads {...defaults} />);
  await screen.findByRole("heading", { name: "一队" });
  fireEvent.click(screen.getByRole("button", { name: /二队/ }));
  expect(within(detail()).getByRole("heading", { name: "二队" })).toBeTruthy();
  fireEvent.click(screen.getByText("平台协作"));
  expect(screen.getByText(/在 Multica 发起成员邀请或任务委派/)).toBeTruthy();
  fireEvent.click(button("解散小队"));
  expect(screen.getByRole("alertdialog").textContent).toContain("二队");
  fireEvent.click(button("取消"));
  expect(bridge.mock.calls.map(([cmd]) => cmd)).toEqual(["list_local_squads"]);
  fireEvent.click(button("解散小队"));
  fireEvent.click(button("确认解散"));
  await screen.findByRole("heading", { name: "一队" });
  expect(rows).toEqual([sample]);
  expect(bridge).toHaveBeenLastCalledWith("dissolve_local_squad", {
    id: "squad-00000000-0000-4000-8000-000000000002",
    expectedRevision: 1,
    confirmed: true,
  });
});

it("keeps a failed draft and stable create id, suppressing repeat submits until a matching receipt", async () => {
  render(<TeamWorkspaceSquads {...defaults} />);
  await createDraft();
  fireEvent.change(lead(), { target: { value: "codex" } });
  let release!: (value: unknown) => void;
  bridge.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        release = resolve;
      }),
  );
  const form = screen.getByRole("form", { name: "创建小队" });
  act(() => {
    fireEvent.submit(form);
    fireEvent.submit(form);
  });
  expect(
    bridge.mock.calls.filter(([cmd]) => cmd === "save_local_squad"),
  ).toHaveLength(1);
  expect(screen.queryByRole("complementary", { name: "小队详情" })).toBeNull();
  await act(async () => release({ revision: 1, squads: [] }));
  expect(screen.getByRole("alert").textContent).toContain("保存回执");
  expect(field().value).toBe("  值班组  ");
  const first = bridge.mock.calls[1];
  fireEvent.click(button("保存小队"));
  await screen.findByRole("heading", { name: "值班组" });
  expect(bridge.mock.calls[2]).toEqual(first);
});

it("retains old members after catalog changes and permits renaming without an available sender", async () => {
  rows = [
    {
      ...sample,
      memberToolIds: ["codex", "retired-tool"],
      leadToolId: "retired-tool",
    },
  ];
  revision = 1;
  render(
    <TeamWorkspaceSquads {...defaults} tools={[]} toolsError="探测暂不可用" />,
  );
  await screen.findByRole("heading", { name: "一队" });
  expect(button("新建小队").disabled).toBe(true);
  expect(
    within(detail()).getByText("负责人").nextElementSibling?.textContent,
  ).toContain("retired-tool");
  fireEvent.click(button("编辑小队"));
  expect(member(/retired-tool/).checked).toBe(true);
  fireEvent.change(field(), { target: { value: "保留成员" } });
  fireEvent.click(button("保存小队"));
  await screen.findByRole("heading", { name: "保留成员" });
  expect(rows[0].memberToolIds).toEqual(["codex", "retired-tool"]);
  expect(rows[0].leadToolId).toBe("retired-tool");
  expect(bridge.mock.calls.map(([cmd]) => cmd)).toEqual([
    "list_local_squads",
    "save_local_squad",
  ]);
});

it("keeps an edit after conflict and requires an explicit reload of the stored version", async () => {
  rows = [sample];
  revision = 1;
  render(<TeamWorkspaceSquads {...defaults} />);
  await screen.findByRole("heading", { name: "一队" });
  fireEvent.click(button("编辑小队"));
  fireEvent.change(field(), { target: { value: "我的修改" } });
  rows = [{ ...sample, name: "其他窗口的修改", revision: 2 }];
  revision = 2;
  fireEvent.click(button("保存小队"));
  await screen.findByText("请重新读取后核对");
  expect(field().value).toBe("我的修改");
  fireEvent.click(button("重新读取"));
  await screen.findByText("小队已在其他窗口更新。");
  expect(button("保存小队").disabled).toBe(true);
  expect(field().value).toBe("我的修改");
  fireEvent.click(button("载入已保存版本"));
  expect(field().value).toBe("其他窗口的修改");
  expect(button("保存小队").disabled).toBe(false);
});

it("blocks mutations on read failure, and ignores a superseded read when a page reopens", async () => {
  bridge.mockRejectedValueOnce(new Error("配置校验失败"));
  const view = render(<TeamWorkspaceSquads {...defaults} />);
  await screen.findByText("配置校验失败");
  expect(button("新建小队").disabled).toBe(true);
  expect(screen.queryByText("暂无小队")).toBeNull();
  let finish!: (value: unknown) => void;
  bridge.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  fireEvent.click(button("重新读取"));
  view.rerender(<TeamWorkspaceSquads {...defaults} active={false} />);
  rows = [sample];
  revision = 1;
  view.rerender(<TeamWorkspaceSquads {...defaults} />);
  await screen.findByRole("heading", { name: "一队" });
  await act(async () => finish({ revision: 0, squads: [] }));
  expect(screen.getByRole("heading", { name: "一队" })).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
  await waitFor(() => expect(button("新建小队").disabled).toBe(false));
});
