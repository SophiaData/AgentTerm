import HostRegistry from "./HostRegistry";
import { listHosts, registerHost } from "./daemonHosts";

export default function RemoteApp() {
  return <HostRegistry list={listHosts} register={registerHost} />;
}
