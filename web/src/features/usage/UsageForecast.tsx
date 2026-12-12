import { type Forecast, forecastSummary } from "@overlord/core/usage/forecast";
import { forecastReadout } from "@overlord/core/usage/forecastReading";
import { useForecastScrub } from "@overlord/core/usage/useForecastScrub";
import { type KeyboardEvent, type PointerEvent, useEffect, useRef, useState } from "react";
import { Cursor, geometry, HEIGHT, Plot } from "./ForecastPlot";
import { gaugeTone } from "./UsageLine";

const DEFAULT_WIDTH = 456;
const MIN_WIDTH = 240;
/** A pointer within this of a refill or a lockout's edge lands on it. */
const SNAP_PX = 10;
/** A press that moves less than this is a click. */
const CLICK_PX = 4;
const HOUR_MS = 3_600_000;
const DAY_MS = 24 * HOUR_MS;

/** The chart's width in px, so a unit of the drawing is a pixel and the labels keep their size at any popover width. */
function useWidth(box: HTMLElement | null): number {
  const [width, setWidth] = useState(DEFAULT_WIDTH);
  useEffect(() => {
    if (box === null) {
      return;
    }
    const measure = () => {
      const measured = Math.round(box.getBoundingClientRect().width);
      if (measured > 0) {
        setWidth(Math.max(MIN_WIDTH, measured));
      }
    };
    measure();
    if (typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver(measure);
    observer.observe(box);
    return () => observer.disconnect();
  }, [box]);
  return width;
}

/** One keyboard step of the cursor, in ms; null for a key the chart does not use. */
function stepOf(event: KeyboardEvent): number | null {
  switch (event.key) {
    case "ArrowRight":
      return event.shiftKey ? 6 * HOUR_MS : HOUR_MS;
    case "ArrowLeft":
      return event.shiftKey ? -6 * HOUR_MS : -HOUR_MS;
    case "PageUp":
      return DAY_MS;
    case "PageDown":
      return -DAY_MS;
    default:
      return null;
  }
}

function Week({
  forecast,
  hot,
  onHot,
}: {
  readonly forecast: Forecast;
  readonly hot: number | null;
  readonly onHot: ((accounts: readonly number[]) => void) | undefined;
}) {
  const [box, setBox] = useState<HTMLDivElement | null>(null);
  const width = useWidth(box);
  const scrub = useForecastScrub(forecast);
  const { reading } = scrub;
  const press = useRef<{ readonly px: number; readonly wasPinned: boolean } | null>(null);
  const g = geometry(forecast, width);
  const readout = forecastReadout(forecast, reading);

  // The accounts refilling under the cursor, for the list to light up.
  const refilling = reading.refills.map((r) => r.accountIndex).join(",");
  useEffect(() => {
    onHot?.(refilling === "" ? [] : refilling.split(",").map(Number));
    return () => onHot?.([]);
  }, [refilling, onHot]);

  /** The pointer's x in drawing units; the cursor goes to the instant under it. */
  const place = (event: PointerEvent<HTMLDivElement>): number => {
    const rect = event.currentTarget.getBoundingClientRect();
    const px = (event.clientX - rect.left) * (rect.width > 0 ? width / rect.width : 1);
    const at =
      forecast.start + ((px - g.left) / (g.right - g.left)) * (forecast.end - forecast.start);
    scrub.place(at, SNAP_PX * g.msPerPx);
    return px;
  };
  const onPointerDown = (event: PointerEvent<HTMLDivElement>) => {
    if (event.pointerType === "mouse" && event.button !== 0) {
      return;
    }
    event.currentTarget.setPointerCapture?.(event.pointerId);
    press.current = { px: place(event), wasPinned: scrub.pinned };
  };
  const onPointerMove = (event: PointerEvent<HTMLDivElement>) => {
    if (press.current !== null || (event.pointerType !== "touch" && !scrub.pinned)) {
      place(event);
    }
  };
  const onPointerUp = (event: PointerEvent<HTMLDivElement>) => {
    const down = press.current;
    press.current = null;
    if (down === null) {
      return;
    }
    const px = place(event);
    // A click on a held cursor lets it go; anything else holds it where it stands.
    scrub.pin(!(down.wasPinned && Math.abs(px - down.px) < CLICK_PX));
  };
  const release = (event: PointerEvent<HTMLDivElement>) => {
    press.current = null;
    if (!scrub.pinned && event.pointerType !== "touch") {
      scrub.clear();
    }
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const step = stepOf(event);
    if (step !== null) {
      scrub.step(step);
    } else if (event.key === "]") {
      scrub.jump(1);
    } else if (event.key === "[") {
      scrub.jump(-1);
    } else if (event.key === "End") {
      scrub.toEnd();
    } else if (event.key === "Home") {
      scrub.clear();
    } else if (event.key === "Escape" && scrub.cursor !== null) {
      // The first Escape lets the cursor go; the popover stays open for the second.
      scrub.clear();
      event.stopPropagation();
      event.nativeEvent.stopImmediatePropagation();
      return;
    } else {
      return;
    }
    event.preventDefault();
  };

  const tone = gaugeTone(100 - forecast.startLeftPct);
  return (
    <figure className="m-0 flex flex-col gap-1">
      <div
        className="flex min-h-8 flex-col text-xs leading-4 tabular-nums"
        data-testid="usage-forecast-readout"
      >
        <span className="flex flex-wrap gap-x-2">
          <span className="font-medium text-foreground">{readout.when}</span>
          <span className="text-foreground">{readout.left}</span>
          {readout.refill === null ? null : (
            <span className="text-muted-foreground">{readout.refill}</span>
          )}
        </span>
        <span className={readout.locked ? "text-destructive" : "text-muted-foreground"}>
          {readout.lock}
        </span>
      </div>
      {/* A slider by hand: one cursor in time, moved by a pointer, a finger or the keys, and read back whole. */}
      <div
        aria-label={`Week forecast: ${forecastSummary(forecast)}`}
        aria-orientation="horizontal"
        aria-valuemax={forecast.end}
        aria-valuemin={forecast.start}
        aria-valuenow={Math.round(reading.at)}
        aria-valuetext={readout.spoken}
        className="cursor-crosshair touch-pan-y select-none rounded-sm outline-none focus-visible:ring-2 focus-visible:ring-ring"
        onBlur={scrub.clear}
        onKeyDown={onKeyDown}
        onPointerCancel={release}
        onPointerDown={onPointerDown}
        onPointerLeave={release}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        ref={setBox}
        role="slider"
        tabIndex={0}
      >
        <svg
          aria-hidden="true"
          className="block overflow-visible"
          height={HEIGHT}
          style={tone}
          viewBox={`0 0 ${width} ${HEIGHT}`}
          width={width}
        >
          <Plot
            activeAt={reading.refills[0]?.at ?? null}
            forecast={forecast}
            hot={hot}
            width={width}
          />
          {scrub.cursor === null ? null : (
            <Cursor forecast={forecast} reading={reading} width={width} />
          )}
        </svg>
      </div>
      {forecast.alt === null ? null : (
        <p className="m-0 flex gap-3 text-[0.6875rem] text-muted-foreground">
          <span className="flex items-center gap-1.5">
            <span aria-hidden="true" className="w-4 border-t-2 border-current" style={tone} />
            at the 6h pace
          </span>
          <span className="flex items-center gap-1.5">
            <span
              aria-hidden="true"
              className="w-4 border-t border-dashed border-current"
              style={tone}
            />
            at the average pace
          </span>
        </p>
      )}
    </figure>
  );
}

/**
 * The pool's share left over the coming week: the curve falls at the consumption pace and steps up at every refill; a
 * hatched stretch is a lockout and a shaded range is where the average pace would put the level instead. A chip over
 * each refill says how much it gives back. A pointer, a finger or the keys scrub it (the readout above names the
 * instant, `[` and `]` hop between refills and lockouts), and a refill under the cursor lights its account in the list
 * through `onHot`, as an account the list hovers (`hot`) lights its refills. Mimic's menu bar draws nothing for a week
 * it cannot say anything about (no pace measured and no refill coming); `forecast` null says Mimic reports no usage.
 */
export function UsageForecast({
  forecast,
  hot = null,
  onHot,
}: {
  readonly forecast: Forecast | null;
  readonly hot?: number | null;
  readonly onHot?: (accounts: readonly number[]) => void;
}) {
  if (forecast === null) {
    return (
      <p className="text-xs text-muted-foreground" data-testid="usage-forecast-empty">
        No forecast yet: Mimic reports no usage.
      </p>
    );
  }
  if (!forecast.paced && forecast.refills.length === 0) {
    return null;
  }
  return <Week forecast={forecast} hot={hot} onHot={onHot} />;
}
