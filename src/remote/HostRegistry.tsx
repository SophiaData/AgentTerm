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
  pairingLink?: string;
};

export default function HostRegistry({ list, register, pairingLink }: Props) {
  const [hosts, setHosts] = useState<RemoteHost[]>([]);
  const [error, setError] = useState<string | null>(null);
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
  return (
    <section aria-label="远程 Host">
      <h2>远程开发机</h2>
      {error ? <p role="alert">{error}</p> : null}
      <ul>
        {hosts.map((host) => (
          <li key={host.id}>
            <strong>{host.name}</strong> <code>{host.address}</code>
            <span> · {host.transport}</span>
            <button type="button" onClick={() => void register(host)}>
              连接
            </button>
          </li>
        ))}
      </ul>
      {!hosts.length && !error ? <p>尚未登记远程 Host。</p> : null}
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
          const host = hosts[0];
          if (host && pairingToken) void register({ ...host, pairingToken });
        }}
        disabled={!pairingToken || !hosts.length}
      >
        重新配对并连接
      </button>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          if (!draft.id || !draft.name || !draft.address || !draft.pairingToken)
            return;
          void register(draft).then(refresh);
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
          <option value="lan">lan</option>
          <option value="tailscale">tailscale</option>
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
        <button type="submit">登记并连接</button>
      </form>
      {pairingLink ? (
        <p>
          移动端配对链接：<code>{pairingLink}</code>
        </p>
      ) : null}
    </section>
  );
}
