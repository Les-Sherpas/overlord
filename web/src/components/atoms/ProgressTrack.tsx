import { Progress as ProgressPrimitive } from "@base-ui/react/progress";
import { cn } from "cn";

function ProgressTrack({ className, ...props }: ProgressPrimitive.Track.Props) {
  return (
    <ProgressPrimitive.Track
      className={cn(
        "relative flex h-1 w-full items-center overflow-x-hidden rounded-xs bg-muted",
        className,
      )}
      data-slot="progress-track"
      {...props}
    />
  );
}

function ProgressIndicator({ className, ...props }: ProgressPrimitive.Indicator.Props) {
  return (
    <ProgressPrimitive.Indicator
      data-slot="progress-indicator"
      className={cn(
        "h-full bg-primary transition-all data-indeterminate:w-1/3 data-indeterminate:animate-progress-slide motion-reduce:data-indeterminate:animate-none",
        className,
      )}
      {...props}
    />
  );
}

export { ProgressIndicator, ProgressTrack };
