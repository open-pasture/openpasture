// A press that has to last: one finger (or the mouse button) held down for a while. The first press
// owns it until it ends, so a second finger can neither start another nor finish the first one, and
// anything that takes the press away (cancel) means nothing goes. Pure: the button draws it.

export interface HoldSays {
  // The press began, or ended in any way.
  onDown: (down: boolean) => void;
  // Held for long enough.
  onDone: () => void;
  // Let go too early.
  onShort: () => void;
}

export function createHold(ms: number, says: HoldSays) {
  let by: number | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const end = () => {
    clearTimeout(timer);
    by = undefined;
    says.onDown(false);
  };
  return {
    // Whether this press took it.
    press(pointer: number): boolean {
      if (by !== undefined) return false;
      by = pointer;
      says.onDown(true);
      timer = setTimeout(() => {
        end();
        says.onDone();
      }, ms);
      return true;
    },
    // Let go, or moved off the button: early, or it would have ended by itself.
    release(pointer: number) {
      if (pointer !== by) return;
      end();
      says.onShort();
    },
    // Taken away: by the pointer named, or whichever has it.
    cancel(pointer?: number) {
      if (by === undefined || (pointer !== undefined && pointer !== by)) return;
      end();
    },
    held: (pointer: number) => pointer === by,
  };
}
