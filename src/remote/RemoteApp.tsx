import HostRegistry from "./HostRegistry";
import {
  connectHost,
  createRemotePairing,
  forgetHost,
  listHosts,
  registerHost,
  revokeRemotePairing,
  revokePairing,
} from "./daemonHosts";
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
      revokePairing={revokePairing}
      createRemotePairing={createRemotePairing}
      revokeRemotePairing={revokeRemotePairing}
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
