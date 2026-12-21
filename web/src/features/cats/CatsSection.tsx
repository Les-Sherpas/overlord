import { defaultCatAt, MAX_CATS, type RosterCat } from "@spare-cycles/cats";
import { PlusIcon, RotateCcwIcon, Trash2Icon } from "lucide-react";
import { Button } from "@/components/atoms/Button";
import { Input } from "@/components/atoms/Input";
import { Switch } from "@/components/atoms/Switch";
import { resetCatsRoster, setCats, setCatsRoster, useCats, useCatsRoster } from "./store";

/** The longest name tag the package draws. */
const NAME_MAX = 24;

/**
 * The cats along the bottom of every page, kept in this browser: on or off, and the roster, left to right (add,
 * rename, recolour, remove down to one, reset to the four). Each edit is saved at once and the strip follows in place.
 */
export function CatsSection() {
  const on = useCats();
  const roster = useCatsRoster();
  const update = (id: string, change: Partial<RosterCat>): void => {
    setCatsRoster(roster.map((cat) => (cat.id === id ? { ...cat, ...change } : cat)));
  };
  const add = (): void => {
    setCatsRoster([
      ...roster,
      {
        color: defaultCatAt(roster.length).color,
        id: crypto.randomUUID(),
        name: `Cat ${roster.length + 1}`,
      },
    ]);
  };
  return (
    <div className="flex flex-col gap-2">
      <div className="flex items-start justify-between gap-4 py-1">
        <div className="flex min-w-0 flex-col gap-0.5">
          <span className="font-medium">Cats along the bottom</span>
          <p
            className="max-w-measure-hint text-pretty text-muted-foreground text-sm"
            id="cats-desc"
          >
            Pixel-art cats walk the bottom of every page, in this browser only.
          </p>
        </div>
        <Switch
          aria-describedby="cats-desc"
          aria-label="Cats along the bottom"
          checked={on}
          onCheckedChange={(next) => setCats(next)}
        />
      </div>
      <ul aria-label="Cats" className="flex flex-col divide-y">
        {roster.map((cat, index) => {
          const n = index + 1;
          return (
            <li className="flex items-center gap-2 py-2" key={cat.id}>
              <Input
                aria-label={`Colour of cat ${n}`}
                className="w-10 shrink-0 p-1 pointer-coarse:w-11"
                onChange={(event) => update(cat.id, { color: event.target.value })}
                type="color"
                value={cat.color.toLowerCase()}
              />
              <Input
                aria-label={`Name of cat ${n}`}
                maxLength={NAME_MAX}
                onChange={(event) => update(cat.id, { name: event.target.value })}
                value={cat.name}
              />
              <Button
                aria-label={`Remove cat ${n}`}
                disabled={roster.length <= 1}
                onClick={() => setCatsRoster(roster.filter((other) => other.id !== cat.id))}
                size="dense"
                iconOnly
                variant="ghost"
              >
                <Trash2Icon />
              </Button>
            </li>
          );
        })}
      </ul>
      <div className="flex flex-wrap gap-2">
        <Button disabled={roster.length >= MAX_CATS} onClick={add} size="dense" variant="outline">
          <PlusIcon data-icon="inline-start" />
          Add cat
        </Button>
        <Button onClick={resetCatsRoster} size="dense" variant="outline">
          <RotateCcwIcon data-icon="inline-start" />
          Reset to the four
        </Button>
      </div>
    </div>
  );
}
