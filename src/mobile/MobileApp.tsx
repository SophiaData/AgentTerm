import MobileApprovalView from "./MobileApprovalView";
import { createDaemonTransport } from "./daemonTransport";

export default function MobileApp() {
  return <MobileApprovalView transport={createDaemonTransport()} />;
}
