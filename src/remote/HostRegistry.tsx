import { useEffect, useState } from "react";
import type { RemotePreview, RemoteTask, remoteTask } from "./daemonHosts";

export type RemoteHost = {
  id: string;
  name: string;
  address: string;
  transport: "loopback" | "lan" | "tailscale";
  enabled: boolean;
  pairingToken?: string;
};

type Props = {
  list: () => Promise<RemoteHost[]>;
  register: (host: RemoteHost) => Promise<void>;
  connect: (id: string) => Promise<void>;
  forget: (id: string) => Promise<void>;
  createPairing: () => Promise<string>;
  revokePairing: () => Promise<void>;
  createRemotePairing: () => Promise<string>;
  revokeRemotePairing: () => Promise<void>;
  taskRequest: typeof remoteTask;
  previewTask: () => Promise<RemotePreview>;
};

export default function HostRegistry({
  list,
  register,
  connect,
  forget,
  createPairing,
  revokePairing,
  createRemotePairing,
  revokeRemotePairing,
  taskRequest,
  previewTask,
}: Props) {
  const [preview, setPreview] = useState<RemotePreview | null>(null);
  const [remote, setRemote] = useState<RemoteTask | null>(null);
  const [device, setDevice] = useState("");
  const [hosts, setHosts] = useState<RemoteHost[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  const [selectedHost, setSelectedHost] = useState("");
  const [pairingLink, setPairingLink] = useState("");
  const [remotePairingToken, setRemotePairingToken] = useState("");
  const [pairingToken, setPairingToken] = useState("");
  const [draft, setDraft] = useState<RemoteHost>({
    id: "",
    name: "",
    address: "127.0.0.1:0",
    transport: "loopback",
    enabled: false,
  });
  const refresh = async () => {
    try {
      setHosts(await list());
      setError(null);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    }
  };
  useEffect(() => {
    void refresh();
  }, []);
  const perform = async (operation: () => Promise<void>, message: string) => {
    setBusy(true);
    setError(null);
    setMessage("");
    try {
      await operation();
      setMessage(message);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section aria-label="远程 Host">
      <h2>远程开发机</h2>
      {error ? <p role="alert">{error}</p> : null}
      {message ? <p role="status">{message}</p> : null}
      <ul>
        {hosts.map((host) => (
          <li key={host.id}>
            <strong>{host.name}</strong> <code>{host.address}</code>
            <span> · {host.transport}</span>
            <button
              type="button"
              disabled={busy}
              onClick={() =>
                void perform(() => connect(host.id), "Host 连接已核实")
              }
            >
              连接
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() =>
                void perform(async () => {
                  await forget(host.id);
                  if (device === host.id) {
                    setDevice("");
                    setRemote(null);
                  }
                  await refresh();
                }, "Host 已移除")
              }
            >
              移除登记
            </button>
          </li>
        ))}
      </ul>
      {!hosts.length && !error ? <p>尚未登记远程 Host。</p> : null}
      <label>
        重新配对的 Host
        <select
          value={selectedHost}
          onChange={(event) => setSelectedHost(event.target.value)}
        >
          <option value="">选择 Host</option>
          {hosts.map((host) => (
            <option key={host.id} value={host.id}>
              {host.name}
            </option>
          ))}
        </select>
      </label>
      <label>
        配对 Token
        <input
          type="password"
          value={pairingToken}
          onChange={(event) => setPairingToken(event.target.value)}
          autoComplete="off"
        />
      </label>
      <button
        type="button"
        onClick={() => {
          const host = hosts.find((candidate) => candidate.id === selectedHost);
          if (host && pairingToken) {
            const value = pairingToken;
            setPairingToken("");
            void perform(
              () => register({ ...host, pairingToken: value }),
              "Host 连接已核实",
            );
          }
        }}
        disabled={
          busy ||
          !pairingToken ||
          !selectedHost ||
          !hosts.some((host) => host.id === selectedHost)
        }
      >
        重新配对并连接
      </button>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          if (!draft.id || !draft.name || !draft.address || !draft.pairingToken)
            return;
          const host = { ...draft };
          setDraft({ ...draft, pairingToken: "" });
          void perform(async () => {
            await register(host);
            await refresh();
          }, "Host 已登记并核实连接");
        }}
      >
        <h3>新增远程 Host</h3>
        <input
          aria-label="Host ID"
          value={draft.id}
          onChange={(event) => setDraft({ ...draft, id: event.target.value })}
          placeholder="Host ID"
        />
        <input
          aria-label="Host 名称"
          value={draft.name}
          onChange={(event) => setDraft({ ...draft, name: event.target.value })}
          placeholder="名称"
        />
        <input
          aria-label="Host 地址"
          value={draft.address}
          onChange={(event) =>
            setDraft({ ...draft, address: event.target.value })
          }
          placeholder="host:port"
        />
        <select
          aria-label="传输方式"
          value={draft.transport}
          onChange={(event) =>
            setDraft({
              ...draft,
              transport: event.target.value as RemoteHost["transport"],
            })
          }
        >
          <option value="loopback">loopback</option>
          <option value="lan">LAN · HTTPS</option>
          <option value="tailscale">Tailscale · HTTPS</option>
        </select>
        <label>
          <input
            type="checkbox"
            checked={draft.enabled}
            onChange={(event) =>
              setDraft({ ...draft, enabled: event.target.checked })
            }
          />{" "}
          显式启用 LAN/Tailscale
        </label>
        <input
          aria-label="新增 Host 配对 Token"
          type="password"
          value={draft.pairingToken ?? ""}
          onChange={(event) =>
            setDraft({ ...draft, pairingToken: event.target.value })
          }
          autoComplete="off"
          placeholder="配对 Token"
        />
        <button type="submit" disabled={busy}>
          登记并连接
        </button>
      </form>
      <button
        type="button"
        disabled={busy}
        onClick={() =>
          void perform(async () => {
            setPairingLink(await createPairing());
          }, "移动审批配对已建立，有效期 15 分钟")
        }
      >
        创建移动审批配对
      </button>
      <button
        type="button"
        disabled={busy}
        onClick={() =>
          void perform(async () => {
            await revokePairing();
            setPairingLink("");
          }, "移动审批配对已撤销")
        }
      >
        撤销移动审批配对
      </button>
      {pairingLink ? (
        <p>
          移动端配对链接：<code>{pairingLink}</code>
        </p>
      ) : null}
      <button
        type="button"
        disabled={busy}
        onClick={() =>
          void perform(async () => {
            setPreview(null);
            setRemotePairingToken(await createRemotePairing());
          }, "远程 runtime 配对已建立，有效期 15 分钟")
        }
      >
        创建远程 runtime 配对
      </button>
      <button
        type="button"
        disabled={busy}
        onClick={() =>
          void perform(async () => {
            await revokeRemotePairing();
            setPreview(null);
            setRemotePairingToken("");
          }, "远程 runtime 配对已撤销")
        }
      >
        撤销远程 runtime 配对
      </button>
      {remotePairingToken ? (
        <p>
          远程 runtime 配对 Token：<code>{remotePairingToken}</code>
          <button
            type="button"
            disabled={busy}
            onClick={() =>
              void perform(async () => {
                setPreview(null);
                setPreview(await previewTask());
              }, "请核对队首任务、工作区和提交版本")
            }
          >
            核对本机队首
          </button>
        </p>
      ) : null}
      {preview ? (
        <div>
          <p>
            任务 {preview.task.taskId} · Worktree {preview.task.worktreeId}
          </p>
          <code>{preview.task.baseSha}</code>
          <p>{preview.dispatch.initialInstruction || "按任务说明执行"}</p>
          <p>
            执行 {preview.dispatch.coderCli ?? "默认 CLI"} · 复核{" "}
            {preview.dispatch.reviewerCli ?? "默认 CLI"}
          </p>
          <p>验收命令 {JSON.stringify(preview.dispatch.verificationArgv)}</p>
          <p>运行预算 {JSON.stringify(preview.dispatch.budgets)}</p>
          <button
            type="button"
            disabled={busy}
            onClick={() =>
              void perform(async () => {
                setPreview(null);
                await taskRequest("remote/authorize", { ...preview.task });
              }, "已允许配对设备启动一次此任务")
            }
          >
            允许配对设备启动一次
          </button>
        </div>
      ) : null}
      <h3>远程执行</h3>
      <select
        aria-label="任务运行机"
        disabled={busy}
        value={device}
        onChange={(event) => {
          setDevice(event.target.value);
          setRemote(null);
        }}
      >
        <option value="">选择已配对的 HTTPS Host</option>
        {hosts
          .filter((host) => host.enabled && host.transport !== "loopback")
          .map((host) => (
            <option key={host.id} value={host.id}>
              {host.name} · {host.address}
            </option>
          ))}
      </select>
      <button
        type="button"
        disabled={busy || !device}
        onClick={() =>
          void perform(async () => {
            setRemote(null);
            setRemote(await taskRequest("host/taskStatus", { id: device }));
          }, "已核实运行机状态")
        }
      >
        核实远程任务
      </button>
      {remote ? (
        <div>
          <p>
            {remote.taskId} · {remote.worktreeId} · {remote.status}
          </p>
          <code>{remote.baseSha}</code>
          <p>运行 ID {remote.runId}</p>
          <button
            type="button"
            disabled={busy || remote.status !== "QUEUED"}
            onClick={() =>
              void perform(async () => {
                setRemote(null);
                try {
                  const runId = remote.runId;
                  const params = { id: device, runId };
                  const result = await taskRequest("host/taskStart", params);
                  setRemote(result);
                } catch {
                  throw new Error("启动结果未知，请核实远程任务，避免重复启动");
                }
              }, "运行机已接收任务")
            }
          >
            启动已授权任务
          </button>
        </div>
      ) : null}
    </section>
  );
}
