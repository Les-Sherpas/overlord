import { onTestFinished } from "vitest";

/** One `element.animate` call: what moved, how, and the run it returned. */
export type Animated = {
  readonly el: Element;
  readonly keyframes: readonly Keyframe[];
  readonly options: KeyframeAnimationOptions;
  readonly run: {
    cancel: () => void;
    cancelled: boolean;
    onfinish: (() => void) | null;
    oncancel: (() => void) | null;
  };
};

/**
 * jsdom has no Web Animations: until the test ends, `element.animate` records each call into the list returned, and its
 * runs finish only when `finish` says. Not in the global setup: Motion reads `animate` on the prototype to pick its
 * engine, and would drive every other test through this stub.
 */
export function stubAnimate(): { readonly calls: Animated[]; readonly finish: () => void } {
  const calls: Animated[] = [];
  Object.defineProperty(Element.prototype, "animate", {
    configurable: true,
    value(this: Element, keyframes: Keyframe[], options: KeyframeAnimationOptions) {
      const run: Animated["run"] = {
        cancel: () => {
          run.cancelled = true;
          run.oncancel?.();
        },
        cancelled: false,
        onfinish: null,
        oncancel: null,
      };
      calls.push({ el: this, keyframes, options, run });
      return run;
    },
  });
  onTestFinished(() => {
    Reflect.deleteProperty(Element.prototype, "animate");
  });
  return {
    calls,
    finish: () => {
      for (const { run } of calls) {
        run.onfinish?.();
      }
    },
  };
}
