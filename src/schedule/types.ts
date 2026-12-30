export type PlaybookParameterKind = "text";

export type PlaybookParameterDefinition = {
  name: string;
  label: string;
  description: string;
  kind: PlaybookParameterKind;
  maxLength: number;
};

export type PlaybookVersion = {
  version: number;
  revision: number;
  name: string;
  description: string;
  template: string;
  parameters: PlaybookParameterDefinition[];
  createdAtMs: number;
};

export type Playbook = {
  id: string;
  revision: number;
  versions: PlaybookVersion[];
};

export type ScheduledTaskPlaybook = {
  playbookId: string;
  version: number;
  revision: number;
  parameters: Record<string, string>;
  parametersSha256: string;
  templateSha256: string;
  promptSha256: string;
};

export type ScheduledRunPlaybook = Omit<
  ScheduledTaskPlaybook,
  "promptSha256"
> & {
  prompt: string;
  promptSha256: string;
};

export type PlaybookExpansion = {
  playbookId: string;
  version: number;
  revision: number;
  parameters: Record<string, string>;
  parametersSha256: string;
  templateSha256: string;
  prompt: string;
  promptSha256: string;
};

export type ScheduledRun = {
  startedAtMs: number;
  finishedAtMs: number;
  status: string;
  exitCode: number | null;
  output: string;
  playbook?: ScheduledRunPlaybook | null;
};

export type ScheduleSpec =
  | { kind: "interval"; minutes: number }
  | { kind: "daily"; hour: number; minute: number }
  | { kind: "cron"; expression: string }
  | { kind: "gitEvent"; event: string };

export type ScheduledTask = {
  id: string;
  name: string;
  projectPath: string;
  toolId: string;
  model: string | null;
  prompt: string;
  playbook?: ScheduledTaskPlaybook | null;
  intervalMinutes?: number;
  schedule?: ScheduleSpec | null;
  timeoutMinutes: number;
  enabled: boolean;
  approvalPending?: boolean;
  nextRunAtMs: number;
  runs: ScheduledRun[];
  sourceSessionId?: string | null;
};
