import HostRegistry from "./HostRegistry";
import { listHosts, registerHost } from "./daemonHosts";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

type Props = { embedded?: boolean };

export function RemoteHostPanel() {
  const [pairingLink, setPairingLink] = useState<string>();
  useEffect(() => {
    void invoke<string>("daemon_pairing_link").then(setPairingLink);
  }, []);
  return (
    <HostRegistry
      list={listHosts}
      register={registerHost}
      pairingLink={pairingLink}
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
