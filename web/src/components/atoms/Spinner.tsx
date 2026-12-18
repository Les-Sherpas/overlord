import { cn } from "cn";
import { Loader2Icon } from "lucide-react";

/** A turning mark for work in progress; announced as "Loading" unless given `aria-hidden` (its caller says it in words). */
function Spinner({ className, ...props }: React.ComponentProps<"svg">) {
  const decorative = props["aria-hidden"] === true || props["aria-hidden"] === "true";
  return (
    <Loader2Icon
      data-slot="spinner"
      {...(decorative ? {} : { "aria-label": "Loading", role: "status" })}
      className={cn("size-4 animate-spin", className)}
      {...props}
    />
  );
}

export { Spinner };
