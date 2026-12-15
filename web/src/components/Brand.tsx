/**
 * The product's name. Not a vocabulary term: a workspace renames its main session, its tickets and its sessions, never the
 * product it runs on.
 */
export const PRODUCT_NAME = "overlord";

/** The brand mark: the product's initial on a primary square, beside its name wherever the product names itself. */
export function BrandMark({ size = "md" }: { readonly size?: "sm" | "md" }) {
  return (
    <div
      aria-hidden="true"
      className={`flex shrink-0 items-center justify-center rounded-sm bg-primary font-mono font-semibold tracking-tighter text-primary-foreground ${size === "sm" ? "size-6 text-xs" : "size-8 text-sm"}`}
    >
      {"›_"}
    </div>
  );
}
