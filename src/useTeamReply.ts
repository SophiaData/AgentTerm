import { useEffect, useRef, useState, type FormEvent } from "react";
import { replyProblem } from "./workbenchState";

/**
 * Draft, validation and in-flight guards for the team reply form. One attempt
 * identity owns one draft: a changed task/generation clears text, error and
 * in-flight markers, and a stale completion can no longer clear the new draft.
 */
export function useTeamReply(
  identity: string,
  busy: boolean,
  canReplyTeam: boolean,
  onReplyTeam?:
    | ((reply: string) => void | boolean | Promise<boolean | undefined>)
    | undefined,
) {
  const identityRef = useRef(identity);
  identityRef.current = identity;
  const [replyDraft, setReplyDraft] = useState({ identity, text: "" });
  const [replyError, setReplyError] = useState<{
    identity: string;
    message: string;
  } | null>(null);
  const [replyBusy, setReplyBusy] = useState(false);
  const replyInFlight = useRef(false);
  const replySubmission = useRef(0);
  useEffect(() => {
    setReplyDraft((current) =>
      current.identity === identity && current.text === ""
        ? current
        : { identity, text: "" },
    );
    setReplyError(null);
    setReplyBusy(false);
    replySubmission.current += 1;
    replyInFlight.current = false;
  }, [identity]);
  const replyText = replyDraft.identity === identity ? replyDraft.text : "";
  const replyErrorText =
    replyError?.identity === identity ? replyError.message : null;
  function changeReply(text: string) {
    setReplyDraft({ identity, text });
    if (replyError) setReplyError(null);
  }
  async function submitTeamReply(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy || replyInFlight.current || !canReplyTeam) return;
    const text = identityRef.current === identity ? replyDraft.text : "";
    const problem = replyProblem(text);
    if (problem) {
      setReplyError({ identity, message: problem });
      return;
    }
    setReplyError(null);
    const submission = ++replySubmission.current;
    replyInFlight.current = true;
    setReplyBusy(true);
    try {
      const result = onReplyTeam?.(text);
      const accepted = result === undefined ? true : await result;
      if (
        accepted &&
        identityRef.current === identity &&
        replySubmission.current === submission
      ) {
        setReplyDraft({ identity, text: "" });
      }
    } finally {
      if (replySubmission.current === submission) {
        replyInFlight.current = false;
        if (identityRef.current === identity) setReplyBusy(false);
      }
    }
  }
  return {
    replyText,
    replyErrorText,
    replyBusy,
    changeReply,
    submitTeamReply,
  };
}
