// @vitest-environment jsdom

import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ProjectFilesView } from "./ProjectFiles";
import { DocumentPreview } from "./DocumentPreview";
import { createFileBrowserStore, type FileBrowserState } from "./fileBrowser";

afterEach(cleanup);

describe("document previews", () => {
  it("renders a raster data URL and escapes HTML in Markdown", () => {
    const preview = render(
      <DocumentPreview
        name="证据.png"
        content=""
        binary={{ media: "image", mime: "image/png", base64: "iVBORw0KGgo=" }}
      />,
    );
    expect(
      screen.getByRole("img", { name: "证据.png" }).getAttribute("src"),
    ).toBe("data:image/png;base64,iVBORw0KGgo=");
    preview.rerender(
      <DocumentPreview
        name="报告.md"
        content={"# 交付报告\n\n<script>unexpected()</script>"}
      />,
    );
    expect(screen.getByText("交付报告")).toBeTruthy();
    expect(screen.getByText("<script>unexpected()</script>")).toBeTruthy();
    expect(preview.container.querySelector("script")).toBeNull();
  });
});

describe("project file search", () => {
  it("distinguishes no match from a genuinely empty loaded scope", async () => {
    const project = { id: "p", name: "项目", path: "E:\\项目" };
    const store = createFileBrowserStore(
      project.id,
      async <T,>() => undefined as T,
    );
    const state: Partial<FileBrowserState> = {
      directories: {
        "": {
          entries: [
            { name: "src", path: "src", kind: "directory", bytes: null },
            { name: "README.md", path: "README.md", kind: "file", bytes: 10 },
          ],
          loaded: true,
          loading: false,
          error: null,
          truncated: false,
        },
      },
    };
    render(
      <ProjectFilesView
        project={project}
        state={{ ...store.getSnapshot(), ...state }}
        store={store}
        onClose={vi.fn()}
      />,
    );
    const user = userEvent.setup();
    await user.type(screen.getByLabelText("搜索文件名"), "not-found");
    expect(screen.getByText("已加载范围无匹配")).toBeTruthy();
    expect(screen.queryByText("空目录")).toBeNull();
    expect(screen.getByText(/搜索仅覆盖已加载目录/)).toBeTruthy();
  });

  it("keeps the loaded tree for a whitespace-only query", async () => {
    const project = { id: "p", name: "项目", path: "E:\\项目" };
    const store = createFileBrowserStore(
      project.id,
      async <T,>() => undefined as T,
    );
    render(
      <ProjectFilesView
        project={project}
        state={{
          ...store.getSnapshot(),
          directories: {
            "": {
              entries: [
                { name: "src", path: "src", kind: "directory", bytes: null },
                {
                  name: "README.md",
                  path: "README.md",
                  kind: "file",
                  bytes: 10,
                },
              ],
              loaded: true,
              loading: false,
              error: null,
              truncated: false,
            },
          },
        }}
        store={store}
        onClose={vi.fn()}
      />,
    );
    const user = userEvent.setup();
    await user.type(screen.getByLabelText("搜索文件名"), "   ");
    expect(screen.getByText("README.md")).toBeTruthy();
    expect(screen.queryByText("已加载范围无匹配")).toBeNull();
    expect(screen.queryByText(/搜索仅覆盖已加载目录/)).toBeNull();
  });

  it("offers a selected, loaded file to the current Agent", async () => {
    const project = { id: "p", name: "项目", path: "E:\\项目" };
    const store = createFileBrowserStore(
      project.id,
      async <T,>() => undefined as T,
    );
    const onReferenceFile = vi.fn();
    render(
      <ProjectFilesView
        project={project}
        state={{
          ...store.getSnapshot(),
          selectedPath: "README.md",
          preview: { path: "README.md", content: "# read", bytes: 6 },
        }}
        store={store}
        onClose={vi.fn()}
        onReferenceFile={onReferenceFile}
      />,
    );
    await userEvent
      .setup()
      .click(screen.getByRole("button", { name: "引用到当前 Agent" }));
    expect(onReferenceFile).toHaveBeenCalledExactlyOnceWith("README.md");
  });
});
