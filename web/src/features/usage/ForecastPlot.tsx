import { locale } from "@overlord/core/i18n/language";
import { TYPE_SCALE } from "@overlord/core/tokens/typography";
import type { Forecast } from "@overlord/core/usage/forecast";
import {
  type ForecastReading,
  forecastDays,
  groupRefills,
} from "@overlord/core/usage/forecastReading";
import { countdown } from "@overlord/core/usage/mimic-status";
import { cn } from "cn";
import { memo, useEffect, useId, useRef } from "react";
import { clamp } from "@/lib/clamp";
import { usageText } from "./usage.i18n";

/** Room left of the plot for the 100 / 50 / 0 labels, right of it, above it for the refill chips, and below it for the days. */
const GUTTER = 26;
const RIGHT = 6;
const TOP = 20;
const PLOT_H = 140;
const AXIS_H = 20;
export const HEIGHT = TOP + PLOT_H + AXIS_H;
/** The chart's labels, in px (the drawing's units are px): 10px scaled with the app's type. */
const AXIS_FONT_PX = 10 * TYPE_SCALE;
/** Refills closer than this share a chip. */
const CHIP_GAP_PX = 30;
/** A lockout drawn wider than this is labelled with how long it lasts. */
const LOCK_LABEL_PX = 96;
/** How far left of its place the plot starts when the chart opens, and how long it takes to settle. */
const SLIDE_PX = 22;
const SLIDE_MS = 600;
/** Day names closer together than this are drawn every other day so they do not overlap. */
const MIN_DAY_SPACING_PX = 34;
/** A day name nearer than this to the plot's start would overlap the "now" label, so it is left out. */
const DAY_LABEL_START_GAP_PX = 28;
/** A day name nearer than this to the plot's right edge would be clipped, so it is left out. */
const DAY_LABEL_END_GAP_PX = 18;

const num = (value: number): string => value.toFixed(2);

/** A chip's text anchor: at the plot's left and right edges it hangs inward so it stays inside the chart. */
function chipAnchor(x: number, chart: Geometry): "start" | "middle" | "end" {
  if (x < chart.left + 14) {
    return "start";
  }
  return x > chart.right - 14 ? "end" : "middle";
}

type Geometry = {
  readonly left: number;
  readonly right: number;
  readonly floor: number;
  readonly msPerPx: number;
  readonly x: (at: number) => number;
  readonly y: (leftPct: number) => number;
};

/** The drawing's scale for a chart `width` px wide: one unit of the drawing is one pixel. */
export function geometry(forecast: Forecast, width: number): Geometry {
  const left = GUTTER;
  const right = width - RIGHT;
  const span = forecast.end - forecast.start;
  return {
    left,
    right,
    floor: TOP + PLOT_H,
    msPerPx: span / (right - left),
    x: (at) => left + ((at - forecast.start) / span) * (right - left),
    y: (leftPct) => TOP + PLOT_H * (1 - clamp(leftPct, 0, 100) / 100),
  };
}

const line = (chart: Geometry, points: Forecast["points"]): string =>
  points
    .map((p, i) => `${i === 0 ? "M" : "L"}${num(chart.x(p.at))} ${num(chart.y(p.leftPct))}`)
    .join(" ");

/** Slides the plot in from the left when the chart opens, on its transform alone; reduced motion draws it in place. */
function useSlideIn() {
  const plot = useRef<SVGGElement>(null);
  useEffect(() => {
    const element = plot.current;
    if (
      element === null ||
      typeof element.animate !== "function" ||
      window.matchMedia("(prefers-reduced-motion: reduce)").matches
    ) {
      return;
    }
    const slide = element.animate(
      [
        { opacity: 0, transform: `translateX(${-SLIDE_PX}px)` },
        { opacity: 1, transform: "translateX(0)" },
      ],
      { duration: SLIDE_MS, easing: "cubic-bezier(0.22, 1, 0.36, 1)" },
    );
    return () => slide.cancel();
  }, []);
  return plot;
}

/** The 100 / 50 / 0 scale, the gridlines, and the day ticks and names under the floor. */
function Axes({ forecast, chart }: { readonly forecast: Forecast; readonly chart: Geometry }) {
  const every = (chart.right - chart.left) / 7 < MIN_DAY_SPACING_PX ? 2 : 1;
  const days = forecastDays(forecast).map((at, i) => {
    const x = chart.x(at);
    return {
      at,
      x,
      named:
        i % every === 0 &&
        x - chart.x(forecast.start) >= DAY_LABEL_START_GAP_PX &&
        x <= chart.right - DAY_LABEL_END_GAP_PX,
    };
  });
  return (
    <>
      <g className="fill-muted-foreground" fontSize={AXIS_FONT_PX}>
        {[100, 50, 0].map((pct) => (
          <text key={pct} textAnchor="end" x={GUTTER - 4} y={chart.y(pct) + 3.5}>
            {pct}
          </text>
        ))}
        <text x={chart.left} y={chart.floor + 15}>
          {usageText("now")}
        </text>
        {days.map((day) => (
          <g key={day.at}>
            <line
              className="stroke-border"
              strokeWidth={1}
              x1={day.x}
              x2={day.x}
              y1={chart.floor}
              y2={chart.floor + 4}
            />
            {day.named ? (
              <text x={day.x + 3} y={chart.floor + 15}>
                {new Date(day.at).toLocaleDateString(locale(), { weekday: "short" })}
              </text>
            ) : null}
          </g>
        ))}
      </g>
      <g className="stroke-border" strokeWidth={1}>
        <line
          strokeOpacity={0.5}
          x1={chart.left}
          x2={chart.right}
          y1={chart.y(100)}
          y2={chart.y(100)}
        />
        <line
          strokeDasharray="1 4"
          x1={chart.left}
          x2={chart.right}
          y1={chart.y(50)}
          y2={chart.y(50)}
        />
        <line x1={chart.left} x2={chart.right} y1={chart.floor} y2={chart.floor} />
      </g>
    </>
  );
}

/** Each stretch with the pool spent, hatched, with how long it lasts when it is wide enough to say. */
function Lockouts({
  forecast,
  chart,
  hatch,
}: {
  readonly forecast: Forecast;
  readonly chart: Geometry;
  readonly hatch: string;
}) {
  return forecast.lockouts.map((lockout) => {
    const x = chart.x(lockout.from);
    const span = chart.x(lockout.to) - x;
    return (
      <g className="text-destructive" data-testid="usage-forecast-lockout" key={lockout.from}>
        {/* i18n-ignore: an SVG paint reference */}
        <rect fill={`url(#${hatch})`} height={PLOT_H} width={span} x={x} y={TOP} />
        <line stroke="currentColor" strokeOpacity={0.6} x1={x} x2={x} y1={TOP} y2={chart.floor} />
        {span >= LOCK_LABEL_PX ? (
          <text
            className="fill-current"
            fontSize={AXIS_FONT_PX}
            textAnchor="middle"
            x={x + span / 2}
            y={TOP + 13}
          >
            {usageText("locked", { countdown: countdown(lockout.to - lockout.from) })}
          </text>
        ) : null}
      </g>
    );
  });
}

/** The range between the two paces: the shaded area and the second curve, dashed. */
function Range({ forecast, chart }: { readonly forecast: Forecast; readonly chart: Geometry }) {
  if (forecast.alt === null) {
    return null;
  }
  const back = [...forecast.points]
    .reverse()
    .map((p) => `L${num(chart.x(p.at))} ${num(chart.y(p.leftPct))}`)
    .join(" ");
  return (
    <>
      <path
        d={`${line(chart, forecast.alt.points)} ${back} Z`}
        data-testid="usage-forecast-band"
        fill="currentColor"
        fillOpacity={0.12}
      />
      <path
        d={line(chart, forecast.alt.points)}
        fill="none"
        stroke="currentColor"
        strokeDasharray="3 3"
        strokeLinejoin="round"
        strokeOpacity={0.6}
        strokeWidth={1.25}
      />
    </>
  );
}

/** A chip over each run of refills: how much it gives back, lit under the cursor or for the hovered account. */
function Chips({
  forecast,
  chart,
  hot,
  activeAt,
}: {
  readonly forecast: Forecast;
  readonly chart: Geometry;
  readonly hot: number | null;
  readonly activeAt: number | null;
}) {
  return groupRefills(forecast.refills, CHIP_GAP_PX * chart.msPerPx).map((chip) => {
    const x = chart.x(chip.at);
    const gain = Math.round(chip.gainPct);
    const lit =
      chip.refills.some((r) => r.at === activeAt) ||
      (hot !== null && chip.refills.some((r) => r.accountIndex === hot));
    return (
      <g
        className={cn(
          "text-muted-foreground",
          lit && "text-foreground",
          hot !== null && !lit && "opacity-35",
        )}
        data-testid="usage-forecast-refill"
        key={chip.at}
      >
        <line
          stroke="currentColor"
          strokeDasharray="2 3"
          strokeWidth={1}
          x1={x}
          x2={x}
          y1={TOP - 3}
          y2={chart.floor}
        />
        <text
          className={cn("fill-current", lit && "font-semibold")}
          fontSize={AXIS_FONT_PX}
          textAnchor={chipAnchor(x, chart)}
          x={x}
          y={TOP - 8}
        >
          {gain > 0 ? `+${gain}%` : usageText("full")}
        </text>
      </g>
    );
  });
}

/**
 * Everything the scrub does not move: the axes, the lockout stretches, the range between the two paces, the curve and a
 * chip per run of refills. Memoised so a pointer sweeping the chart draws only the cursor.
 */
export const Plot = memo(function Plot({
  forecast,
  width,
  hot,
  activeAt,
}: {
  readonly forecast: Forecast;
  readonly width: number;
  /** The account the list is hovering: its refills stand out and the others fall back. */
  readonly hot: number | null;
  /** The instant of the refill the cursor stands on. */
  readonly activeAt: number | null;
}) {
  const chart = geometry(forecast, width);
  const id = useId();
  const plot = useSlideIn();
  const curve = line(chart, forecast.points);
  const first = forecast.points[0];
  const fadeId = `${id}-fade`;
  const hatchId = `${id}-hatch`;
  const fadeFill = `url(#${fadeId})`;
  return (
    <>
      <defs>
        <linearGradient id={fadeId} x1="0" x2="0" y1="0" y2="1">
          <stop offset="0" stopColor="currentColor" stopOpacity={0.3} />
          <stop offset="1" stopColor="currentColor" stopOpacity={0.02} />
        </linearGradient>
        <pattern
          height="6"
          id={hatchId}
          patternTransform="rotate(45)"
          patternUnits="userSpaceOnUse"
          width="6"
        >
          <line
            stroke="currentColor"
            strokeOpacity={0.4}
            strokeWidth={2}
            x1="0"
            x2="0"
            y1="0"
            y2="6"
          />
        </pattern>
      </defs>
      <Axes forecast={forecast} chart={chart} />
      <g ref={plot}>
        <Lockouts forecast={forecast} chart={chart} hatch={hatchId} />
        <Range forecast={forecast} chart={chart} />
        <path
          d={`${curve} L${num(chart.right)} ${num(chart.floor)} L${num(chart.left)} ${num(chart.floor)} Z`}
          fill={fadeFill}
        />
        <Chips activeAt={activeAt} forecast={forecast} chart={chart} hot={hot} />
        <path d={curve} fill="none" stroke="currentColor" strokeLinejoin="round" strokeWidth={2} />
        {first === undefined ? null : (
          <circle cx={chart.x(first.at)} cy={chart.y(first.leftPct)} fill="currentColor" r={3} />
        )}
      </g>
    </>
  );
});

/** The scrub's mark: a hairline, a ring on the curve and, with two curves, a smaller one on the other. */
export function Cursor({
  forecast,
  width,
  reading,
}: {
  readonly forecast: Forecast;
  readonly width: number;
  readonly reading: ForecastReading;
}) {
  const chart = geometry(forecast, width);
  const x = chart.x(reading.at);
  return (
    <g data-testid="usage-forecast-cursor" pointerEvents="none">
      <line stroke="currentColor" strokeOpacity={0.5} x1={x} x2={x} y1={TOP - 3} y2={chart.floor} />
      {reading.altLeftPct === null ? null : (
        <circle
          className="fill-popover"
          cx={x}
          cy={chart.y(reading.altLeftPct)}
          r={2.5}
          stroke="currentColor"
          strokeOpacity={0.6}
          strokeWidth={1.25}
        />
      )}
      <circle
        className="fill-popover"
        cx={x}
        cy={chart.y(reading.leftPct)}
        r={4}
        stroke="currentColor"
        strokeWidth={1.75}
      />
    </g>
  );
}
