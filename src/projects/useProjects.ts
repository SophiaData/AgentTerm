import { useCallback, useEffect, useRef, useState } from "react";
import type { Project } from "./types";

function errorMessage(error: unknown, fallback: string): string {
  const detail = error instanceof Error ? error.message : String(error);

  return detail ? `${fallback}：${detail}` : fallback;
}

interface FrozenRemoval {
  project: Project;
  registrationId: string;
  version: string;
}

function record(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

function sameProject(value: unknown, project: Project) {
  return (
    record(value) &&
    value.id === project.id &&
    value.path === project.path &&
    value.name === project.name
  );
}

function freezeRemoval(value: unknown, project: Project): FrozenRemoval {
  if (
    !record(value) ||
    !sameProject(value.project, project) ||
    typeof value.registrationId !== "string" ||
    !/^[a-f0-9]{64}$/.test(value.registrationId) ||
    typeof value.version !== "string" ||
    !/^[a-f0-9]{64}$/.test(value.version)
  ) {
    throw Error("未收到所选项目的登记身份和资料版本。");
  }
  return {
    project: { ...project },
    registrationId: value.registrationId,
    version: value.version,
  };
}

export function useProjects() {
  const [projects, setProjects] = useState<Project[]>([]);
  const [adding, setAdding] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState<FrozenRemoval | null>(null);
  const currentRemoval = useRef<FrozenRemoval | null>(null);
  const removingIds = useRef(new Set<string>());
  const removalVersion = useRef(0);
  const mounted = useRef(false);
  const loadVersion = useRef(0);

  const pendingRemoval =
    pending && projects.some((project) => sameProject(project, pending.project))
      ? pending.project
      : null;

  const readProjects = useCallback(async (removalTicket?: number) => {
    const version = ++loadVersion.current;
    if (removalTicket === undefined) {
      setLoading(true);
      setError(null);
    }
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const existing: unknown = await invoke("list_projects");
      if (
        !Array.isArray(existing) ||
        !existing.every(
          (project): project is Project =>
            record(project) &&
            typeof project.id === "string" &&
            typeof project.name === "string" &&
            typeof project.path === "string",
        )
      ) {
        throw Error("项目列表回执无效。");
      }
      if (version !== loadVersion.current) return;
      const confirmation = currentRemoval.current;
      if (
        confirmation &&
        !existing.some((project) => sameProject(project, confirmation.project))
      ) {
        currentRemoval.current = null;
        setPending(null);
      }
      setProjects(existing);
    } catch (error) {
      if (version !== loadVersion.current) return;
      if (
        removalTicket === undefined ||
        removalTicket === removalVersion.current
      )
        setError(errorMessage(error, "无法读取项目列表"));
    } finally {
      if (version === loadVersion.current) setLoading(false);
    }
  }, []);

  const load = useCallback(() => readProjects(), [readProjects]);
  useEffect(() => {
    mounted.current = true;
    void load();
    return () => {
      mounted.current = false;
      loadVersion.current++;
      removalVersion.current++;
      currentRemoval.current = null;
    };
  }, [load]);

  const add = useCallback(async () => {
    setAdding(true);
    setError(null);

    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const selected = await open({
        directory: true,
        multiple: false,
        title: "选择项目文件夹",
      });

      if (typeof selected !== "string") {
        return;
      }

      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("add_project", { path: selected });
      await readProjects();
    } catch (error) {
      setError(errorMessage(error, "无法添加项目"));
    } finally {
      setAdding(false);
    }
  }, [readProjects]);

  const cancelRemove = useCallback(() => {
    removalVersion.current++;
    currentRemoval.current = null;
    setPending(null);
  }, []);

  const requestRemove = useCallback(
    async (id: string) => {
      if (removingIds.current.has(id)) return;
      const ticket = ++removalVersion.current;
      currentRemoval.current = null;
      setPending(null);
      setError(null);
      const project = projects.find((entry) => entry.id === id);
      if (!project || loading) return;
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        if (ticket !== removalVersion.current) return;
        const result: unknown = await invoke("get_project_context", {
          projectId: id,
        });
        if (ticket !== removalVersion.current) return;
        const frozen = freezeRemoval(result, project);
        currentRemoval.current = frozen;
        setPending(frozen);
      } catch (reason) {
        if (ticket === removalVersion.current)
          setError(errorMessage(reason, "无法核对所选项目"));
      }
    },
    [projects, loading],
  );

  const confirmRemove = useCallback(async () => {
    // A confirmation belongs to one render of one frozen registration.
    if (!pending || pending !== currentRemoval.current || !pendingRemoval)
      return;
    const ticket = ++removalVersion.current;
    currentRemoval.current = null;
    removingIds.current.add(pending.project.id);
    setPending(null);
    setError(null);
    let dispatched = false;
    let failure: string | undefined;
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      if (ticket !== removalVersion.current) return;
      dispatched = true;
      const receipt: unknown = await invoke("remove_project_registration", {
        projectId: pending.project.id,
        expectedRegistrationId: pending.registrationId,
        expectedVersion: pending.version,
        confirmed: true,
      });
      if (!sameProject(receipt, pending.project))
        throw Error("移除回执无法核对。");
    } catch (reason) {
      failure = errorMessage(reason, "无法确认移除结果，请重新核对项目");
    } finally {
      // Reconcile even after a switch: the old write may have succeeded. Its feedback belongs only to its own dialog.
      if (dispatched && mounted.current) await readProjects(ticket);
      removingIds.current.delete(pending.project.id);
      if (failure && ticket === removalVersion.current) setError(failure);
    }
  }, [pending, pendingRemoval, readProjects]);

  return {
    projects,
    busy: adding,
    loading,
    error,
    pendingRemoval,
    add,
    requestRemove,
    cancelRemove,
    confirmRemove,
    refresh: load,
  };
}
