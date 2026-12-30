export type AcpPhase = "connecting" | "ready" | "exited" | "error";

export type AcpConfigChoice = {
  value: string;
  name: string;
  group?: string | null;
  description?: string | null;
};

export type AcpConfigOption = {
  id: string;
  name: string;
  category?: string | null;
  currentValue: string;
  choices: AcpConfigChoice[];
};

export type AcpMessage = {
  id: string;
  role: "user" | "assistant" | "thought" | "system";
  text: string;
};

export type AcpToolCall = {
  id: string;
  title: string;
  name?: string | null;
  kind?: string | null;
  status: string;
  input?: string | null;
  detail?: string | null;
};

export type AcpUsage = {
  used: number;
  size: number;
};

export type AcpTimelineEntry = {
  kind: "message" | "tool";
  id: string;
};

export type AcpPermissionOption = {
  optionId: string;
  name: string;
  kind?: string | null;
};

export type AcpPermissionAction =
  "allow_once" | "reject_once" | "allow_always" | "reject_always" | "cancel";

export type AcpPermissionRequest = {
  requestId: string;
  title: string;
  description?: string | null;
  toolCallId?: string | null;
  options: AcpPermissionOption[];
};

export type AcpApprovalToolKind = "read";

export type AcpApprovalOptionKind = "allow_once";

export type AcpApprovalTargetScopeKind = "singleProjectFile";

export type AcpApprovalTargetScope = {
  kind: AcpApprovalTargetScopeKind;
  relativePath: string;
};

export type AcpApprovalPolicy = {
  policyId: string;
  policyRevision: number;
  projectPath: string;
  sessionId: string;
  cliSessionId: string;
  toolKind: AcpApprovalToolKind;
  targetScope: AcpApprovalTargetScope;
  optionKind: AcpApprovalOptionKind;
  fingerprint: string;
};

export type AcpApprovalShadowFailureReason =
  | "missingOptionIdentities"
  | "invalidOptionIdentities"
  | "unsupportedOptionKind"
  | "permanentOptionPresent"
  | "noAllowOnceOption"
  | "ambiguousAllowOnce"
  | "missingTrustedStructuredScope"
  | "noMatchingPolicy"
  | "ambiguousPolicies";

export type AcpApprovalShadowDecision =
  | { kind: "shadowDisabled" }
  | { kind: "failedClosed"; reason: AcpApprovalShadowFailureReason }
  | {
      kind: "wouldAllowOnceShadowOnly";
      policyId: string;
      policyFingerprint: string;
    };

export type AcpApprovalShadowAudit = {
  auditId: string;
  evaluatedAtMs: number;
  policyRevision: number;
  sessionId: string;
  projectPath: string;
  cliSessionId: string | null;
  permissionGeneration: number;
  requestId: string;
  toolCallId: string | null;
  requestFingerprint: string;
  decision: AcpApprovalShadowDecision;
  autoResponseSent: boolean;
  fingerprint: string;
};

export type AcpPolicyShadowSnapshot = {
  revision: number;
  shadowEnabled: boolean;
  policies: AcpApprovalPolicy[];
  audits: AcpApprovalShadowAudit[];
  automaticResponseSupported: boolean;
  trustedScopeAvailable: boolean;
};

export type AcpCommandSpec = {
  name: string;
  description: string;
  inputHint?: string | null;
};

export type AcpImageAttachment = {
  mimeType: string;
  data: string;
  name?: string | null;
};

export type AcpSnapshot = {
  phase: AcpPhase;
  busy: boolean;
  activeTurnId?: number | null;
  cancelRequestedAtMs?: number | null;
  cliSessionId?: string | null;
  error?: string | null;
  exitReason?: string | null;
  messages: AcpMessage[];
  toolCalls: AcpToolCall[];
  timeline?: AcpTimelineEntry[];
  usage?: AcpUsage | null;
  availableCommands?: AcpCommandSpec[];
  configOptions?: AcpConfigOption[];
  pendingPermission?: AcpPermissionRequest | null;
  version: number;
};

export function isAcpTool(toolId: string): boolean {
  return toolId === "dsh";
}
