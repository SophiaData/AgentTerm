import HostRegistry from "./HostRegistry";
import { connectHost, forgetHost, listHosts, registerHost } from "./daemonHosts";
import { invoke } from "@tauri-apps/api/core";

type Props = { embedded?: boolean };

export function RemoteHostPanel() {
  return (
    <HostRegistry
      list={listHosts}
      register={registerHost}
      connect={connectHost}
      forget={forgetHost}
      createPairing={() => invoke<string>("daemon_pairing_link")}
      revokePairing={async () => {
        await invoke("daemon_rpc", {
          method: "mobile/pairingRevoke",
          params: {},
        });
      }}
    />
  );
}

export default function RemoteApp({ embedded = false }: Props) {
  const panel = <RemoteHostPanel />;
  return embedded ? (
    panel
  ) : (
    <main aria-label="远程 Host 与移动配对">{panel}</main>
  );
}
