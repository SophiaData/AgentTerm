type ImeEvent = {
  isComposing?: boolean;
  keyCode?: number;
};

export function isImeComposing(event: ImeEvent): boolean {
  return Boolean(event.isComposing || event.keyCode === 229);
}

export function isReactImeComposing(event: { nativeEvent: ImeEvent }): boolean {
  return isImeComposing(event.nativeEvent);
}

export function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return (
    target.isContentEditable ||
    target.tagName === "INPUT" ||
    target.tagName === "TEXTAREA" ||
    target.tagName === "SELECT"
  );
}
