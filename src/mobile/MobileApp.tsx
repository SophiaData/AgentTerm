import { useState } from "react";
import MobileApprovalView, {
  controlPlaneErrorMessage,
} from "./MobileApprovalView";
import { createDaemonTransport } from "./daemonTransport";

export default function MobileApp() {
  const [connection] = useState(() => {
    try {
      return { transport: createDaemonTransport(), error: null };
    } catch (reason) {
      return { transport: null, error: controlPlaneErrorMessage(reason) };
    }
  });
  if (!connection.transport) {
    return (
      <main aria-label="移动端审批">
        <p role="alert">{connection.error}</p>
      </main>
    );
  }
  return <MobileApprovalView transport={connection.transport} />;
}
