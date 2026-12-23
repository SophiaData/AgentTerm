import { describe, expect, it } from "vitest";
import { parseStoredLayout, resolvePanelLayout } from "./layout";

describe("layout persistence", () => {
  it("accepts valid version two layout values", () => {
    expect(
      parseStoredLayout(
        JSON.stringify({
          version: 2,
          sidebarWidth: 220,
          sideWidth: 420,
          filesOpen: true,
          projectId: "E:\\AgentTerm",
        }),
      ),
    ).toEqual({
      sidebarWidth: 220,
      sideWidth: 420,
      filesOpen: true,
      projectId: "E:\\AgentTerm",
    });
  });

  it.each([
    "{broken",
    '{"version":1}',
    '{"version":2,"sidebarWidth":-1,"sideWidth":420,"filesOpen":true,"projectId":null}',
    '{"version":2,"sidebarWidth":220,"sideWidth":"wide","filesOpen":true,"projectId":null}',
    '{"version":2,"sidebarWidth":220,"sideWidth":420,"filesOpen":"yes","projectId":null}',
    '{"version":2,"sidebarWidth":220,"sideWidth":420,"filesOpen":true,"projectId":42}',
  ])("rejects invalid stored layout %s", (value) => {
    expect(parseStoredLayout(value)).toBeNull();
  });
});

describe("panel layout", () => {
  it("reserves room for the terminal when both panels are docked", () => {
    expect(
      resolvePanelLayout({
        viewportWidth: 1360,
        sidebarVisible: true,
        drawerVisible: true,
        sidebarWidth: 600,
        sideWidth: 900,
      }),
    ).toEqual({ sidebar: 584, sidebarMax: 584, drawer: 240, drawerMax: 240 });
  });

  it("restores the saved sidebar when the drawer is closed", () => {
    expect(
      resolvePanelLayout({
        viewportWidth: 1360,
        sidebarVisible: true,
        drawerVisible: false,
        sidebarWidth: 600,
        sideWidth: 900,
      }).sidebar,
    ).toBe(600);
  });

  it("reclaims the sidebar space when it is collapsed", () => {
    expect(
      resolvePanelLayout({
        viewportWidth: 1360,
        sidebarVisible: false,
        drawerVisible: true,
        sidebarWidth: 600,
        sideWidth: 900,
      }).drawer,
    ).toBe(824);
  });

  it("keeps the overlay resizable up to the space beside the rail", () => {
    expect(
      resolvePanelLayout({
        viewportWidth: 720,
        sidebarVisible: false,
        drawerVisible: true,
        sidebarWidth: 600,
        sideWidth: 900,
      }),
    ).toEqual({ sidebar: 600, sidebarMax: 600, drawer: 664, drawerMax: 664 });
  });
});
