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
};

export default function HostRegistry({ list, register }: Props) {
  const [hosts, setHosts] = useState<RemoteHost[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [pairingToken, setPairingToken] = useState("");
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
    </section>
  );
}
