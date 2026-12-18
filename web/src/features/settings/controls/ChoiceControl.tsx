import type { ControlProps } from "@overlord/core/settings/control";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/atoms/Select";

type Option = { readonly value: string; readonly label: string; readonly description?: string };

/** The options an `enum` cycles through or a `submenu` lists, as one list. */
function optionsOf(row: ControlProps["row"]): readonly Option[] {
  const c = row.control;
  if (c.k === "enum") {
    return c.values.map((value) => ({ label: value, value }));
  }
  return c.k === "submenu" ? c.options : [];
}

/** One value among a fixed few: an `enum` row's values or a `submenu` row's options with their descriptions. */
export function ChoiceControl({ row, write, disabled, describedBy }: ControlProps) {
  const options = optionsOf(row);
  return (
    <Select
      disabled={disabled}
      items={options.map((o) => ({ label: o.label, value: o.value }))}
      onValueChange={(value) => {
        if (value !== null && value !== row.value) {
          write(value);
        }
      }}
      value={row.value}
    >
      <SelectTrigger aria-describedby={describedBy} aria-label={row.label} className="w-full">
        {/* A long label ends in an ellipsis inside the field rather than widening it. */}
        <SelectValue className="min-w-0">
          {(value: string | null) => (
            <span className="truncate">
              {options.find((o) => o.value === value)?.label ?? value}
            </span>
          )}
        </SelectValue>
      </SelectTrigger>
      <SelectContent>
        {options.map((o) => (
          <SelectItem key={o.value} value={o.value}>
            <span className="flex flex-col">
              <span>{o.label}</span>
              {o.description === undefined ? null : (
                <span className="text-muted-foreground text-xs">{o.description}</span>
              )}
            </span>
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}
