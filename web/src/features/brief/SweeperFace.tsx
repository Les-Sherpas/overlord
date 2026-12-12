import { cn } from "cn";

/**
 * The sweeper's face, at the end of Keep in mind's heading: a round cap-wearing face. Awake (eyes open, brows up, a
 * small bob) while the sweeper goes through the notes; asleep (eyes closed, still) otherwise.
 */
export function SweeperFace({ sweeping }: { readonly sweeping: boolean }) {
  return (
    <span
      className={cn(
        "inline-flex size-6 items-center justify-center rounded-full border border-border bg-card text-foreground",
        sweeping && "motion-safe:animate-sweeper-bob",
      )}
      data-sweeping={sweeping}
      role="img"
      aria-label={sweeping ? "The sweeper is going through your notes" : "The sweeper is resting"}
      title={sweeping ? "Sweeping your notes" : "Sweeper: resting"}
    >
      <svg aria-hidden="true" className="size-5" fill="none" viewBox="0 0 24 24">
        <path className="fill-primary" d="M4.5 10.5C4.5 6 7.7 3.5 12 3.5s7.5 2.5 7.5 7h-15Z" />
        <path className="fill-primary" d="M3 10.5h18v1.6H3z" />
        <circle className="stroke-current" cx="12" cy="15.5" r="6" strokeWidth="1.3" />
        {sweeping ? (
          <>
            <circle className="fill-current" cx="9.6" cy="14.6" r="0.95" />
            <circle className="fill-current" cx="14.4" cy="14.6" r="0.95" />
            <path
              className="stroke-current"
              d="M9.8 17.6c1.3 1.1 3.1 1.1 4.4 0"
              strokeLinecap="round"
              strokeWidth="1.2"
            />
          </>
        ) : (
          <path
            className="stroke-current"
            d="M8.7 14.8c.8.6 1.6.6 2.4 0M12.9 14.8c.8.6 1.6.6 2.4 0M10.4 17.8h3.2"
            strokeLinecap="round"
            strokeWidth="1.2"
          />
        )}
      </svg>
    </span>
  );
}
