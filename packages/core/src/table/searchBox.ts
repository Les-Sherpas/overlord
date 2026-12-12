import { useEffect, useRef, useState } from "react";

/**
 * A field's text, sent on as `onChange` `delay` ms after the last key (at once for 0): the field keeps every key while
 * the sent value lags behind. `clear` empties it and sends that at once. A `value` that changes from elsewhere (a
 * Clear filters, Back) replaces the text; the echo of what was sent does not, so keys typed since are kept.
 */
export function useSettledText(
  value: string,
  delay: number,
  onChange: (text: string) => void,
): readonly [string, (text: string) => void, () => void] {
  const [typed, setTyped] = useState(value);
  const sent = useRef(value);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  // The timer sends through the latest `onChange`, so a view changed meanwhile is not sent back stale.
  const latest = useRef(onChange);
  useEffect(() => {
    latest.current = onChange;
  });
  useEffect(() => {
    if (value !== sent.current) {
      clearTimeout(timer.current);
      sent.current = value;
      setTyped(value);
    }
  }, [value]);
  useEffect(() => () => clearTimeout(timer.current), []);
  const send = (text: string) => {
    clearTimeout(timer.current);
    sent.current = text;
    latest.current(text);
  };
  const type = (text: string) => {
    setTyped(text);
    if (delay === 0) {
      send(text);
      return;
    }
    clearTimeout(timer.current);
    timer.current = setTimeout(() => send(text), delay);
  };
  const clear = () => {
    setTyped("");
    send("");
  };
  return [typed, type, clear];
}

/** The search box's placeholder: the label with its `/` hint only while `/` works there, which a touch screen has no key for. */
export function searchPlaceholder(label: string, slash: boolean, coarse: boolean): string {
  return slash && !coarse ? label : label.replace(/^\/\s*/u, "");
}
