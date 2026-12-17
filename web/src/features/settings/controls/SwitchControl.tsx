import type { ControlProps } from "@overlord/core/settings/control";
import { switchOn } from "@overlord/core/settings/rows";
import { Switch } from "@/components/ui/switch";
import { controlsText } from "./controls.i18n";

/**
 * On or off, said in words after the switch; the switch shows the stored state until the write lands. The switch comes
 * first and its word holds one width, so every row's switch sits on the same edge of the control column.
 */
export function SwitchControl({ row, write, disabled, describedBy }: ControlProps) {
  const on = switchOn(row);
  return (
    <span className="flex items-center gap-2">
      <Switch
        aria-describedby={describedBy}
        aria-label={row.label}
        checked={on}
        disabled={disabled}
        onCheckedChange={(next) => write(next ? "on" : "off")}
      />
      <span aria-hidden="true" className="w-6 text-muted-foreground text-xs">
        {controlsText(on ? "on" : "off")}
      </span>
    </span>
  );
}
