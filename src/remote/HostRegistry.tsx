import { useEffect, useState } from "react";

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
}: Props) {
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
          <option value="lan" disabled>
            lan（待加密传输）
          </option>
          <option value="tailscale" disabled>
            tailscale（待加密传输）
          </option>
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
            setRemotePairingToken("");
          }, "远程 runtime 配对已撤销")
        }
      >
        撤销远程 runtime 配对
      </button>
      {remotePairingToken ? (
        <p>
          远程 runtime 配对 Token：<code>{remotePairingToken}</code>
        </p>
      ) : null}
    </section>
  );
}
