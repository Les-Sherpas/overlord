/**
 * Settings' MCP servers: every server of the agent dir's `mcp.json`, where it stands, and what applies to it: add and
 * remove, enable and disable, and for an HTTP server the MCP OAuth login (the authorization page opens in a new tab;
 * the row shows the login overlordd has omp run until it completes, with a field for the address a browser on another
 * machine ends on). A change reaches the sessions started after it; a running session keeps the servers it mounted
 * until it restarts.
 */

import type { McpServer } from "@overlord/api/client/types.gen";
import { MainModel } from "@overlord/core/settings/control";
import {
  EMPTY_MCP_SERVER_FORM,
  loginAction,
  type McpServerForm,
  mcpServerBody,
  type ServerStatusTone,
  serverStatus,
  serverTarget,
  toolsCount,
  useMcpServersPage,
} from "@overlord/core/settings/mcpServers";
import { word } from "@overlord/core/vocab";
import { cn } from "cn";
import { EllipsisIcon, PlusIcon, Trash2Icon } from "lucide-react";
import { useContext, useState } from "react";
import { Callout } from "@/components/panel/Callout";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { openLoginTab } from "@/lib/loginTab";
import { mcpServersText } from "./McpServers.i18n";
import { LIST_ITEM, PART_HEADING, ROW_LIST } from "./Row";

/**
 * Each status dot's look, told apart by shape as well as colour as the tasks' activity dot is: green mounted, red not
 * mounted for a fault, grey switched off, a hollow ring while omp has not answered.
 */
const STATUS_DOT: Readonly<Record<ServerStatusTone, string>> = {
  down: "bg-destructive-core",
  off: "bg-subtle-foreground",
  pending: "border border-subtle-foreground",
  up: "bg-ok-core",
};

/**
 * Where a server stands, as a dot after its name, in words to a screen reader and on hover; where nothing hovers (a
 * phone, a touch screen) its state is written beside it in neutral text.
 */
function StatusDot({ server }: { readonly server: McpServer }) {
  const status = serverStatus(server);
  return (
    <>
      <span
        aria-label={status.label}
        className={cn("inline-flex size-2 shrink-0 rounded-full", STATUS_DOT[status.tone])}
        role="img"
        title={status.label}
      />
      <span
        aria-hidden="true"
        className="hidden font-normal text-muted-foreground text-xs max-md:inline pointer-coarse:inline"
      >
        {status.word}
      </span>
    </>
  );
}

/** Where a server stands and what it tells about itself: name and state, transport, target, Overlord's note, tools, error. */
function ServerFacts({ server }: { readonly server: McpServer }) {
  return (
    <div className="flex min-w-0 flex-[1_1_16rem] flex-col gap-0.5">
      <span className="flex flex-wrap items-center gap-x-2 font-medium">
        <span className="inline-flex min-w-0 items-center gap-1.5">
          <span className="min-w-0 wrap-anywhere">{server.name}</span>
          <StatusDot server={server} />
        </span>
        <span className="font-normal text-muted-foreground text-xs">{server.transport}</span>
      </span>
      {/* Truncated at the desk, where the title shows it on hover; written in full on a phone or a touch screen. */}
      <span
        className="truncate font-mono text-muted-foreground text-xs max-md:whitespace-normal max-md:wrap-anywhere pointer-coarse:whitespace-normal pointer-coarse:wrap-anywhere"
        title={serverTarget(server)}
      >
        {serverTarget(server)}
      </span>
      {server.managed ? (
        <span className="text-muted-foreground text-xs">{mcpServersText("managed")}</span>
      ) : null}
      <span className="text-muted-foreground text-xs tabular-nums">
        {server.checking && server.state !== "checking"
          ? mcpServersText("checkingAgain", { tools: toolsCount(server) })
          : toolsCount(server)}
      </span>
      {server.error === undefined ? null : (
        // omp's error may hold a URL or a path with no break in it: it wraps anywhere rather than widen the row.
        <span className="text-muted-foreground text-xs wrap-anywhere">{server.error}</span>
      )}
    </div>
  );
}

/** Overlord's own server: what it is and where it stands, nothing to change. */
function ManagedRow({ server }: { readonly server: McpServer }) {
  return (
    <li className="flex px-4 py-3.5 text-sm">
      <ServerFacts server={server} />
    </li>
  );
}

/**
 * The login omp waits on for a server: a link to its page again, and when omp's redirect comes back to overlordd's
 * machine, the field for the address a browser elsewhere ends on (a page that does not load, `localhost:…/callback`).
 */
function WaitingLogin({
  server,
  url,
  paste,
  finishing,
  onFinish,
}: {
  readonly server: string;
  readonly url: string;
  readonly paste: boolean;
  readonly finishing: boolean;
  readonly onFinish: (address: string) => void;
}) {
  const [address, setAddress] = useState("");
  const field = `mcp-login-address-${server}`;
  return (
    <form
      className="flex basis-full flex-col gap-1.5 text-xs"
      onSubmit={(event) => {
        event.preventDefault();
        if (address.trim() !== "") {
          onFinish(address.trim());
        }
      }}
    >
      <p className="text-muted-foreground">
        {mcpServersText.rich("waiting", {
          link: (inner) => (
            // i18n-ignore: a rel value
            <a className="underline" href={url} rel="noopener noreferrer" target="_blank">
              {inner}
            </a>
          ),
        })}
      </p>
      {paste ? (
        <>
          <Label className="font-normal text-muted-foreground text-xs" htmlFor={field}>
            {mcpServersText("pasteAddress")}
          </Label>
          <div className="flex gap-2">
            <Input
              autoComplete="off"
              className="h-8 font-mono text-xs"
              id={field}
              onChange={(event) => setAddress(event.target.value)}
              // i18n-ignore: a URL sample
              placeholder="http://localhost:…/callback?code=…"
              value={address}
            />
            <Button disabled={finishing || address.trim() === ""} size="sm" type="submit">
              {mcpServersText("finishLogin")}
            </Button>
          </div>
        </>
      ) : null}
    </form>
  );
}

/**
 * The trailing controls' columns, the same on every row so they line up down the list: the login slot (kept empty
 * on a row with no login, wide enough for its Log in button), Remove, then the switch at the row's right edge.
 */
const CONTROL_COLUMNS = "grid grid-cols-[4.5rem_auto_auto] items-center justify-items-end gap-2";

/**
 * A server of mcp.json: its facts, then its controls, which wrap under the facts when the row is too narrow for both.
 * A login is a button only when one is needed or the last one failed; a server that can log in but needs no login keeps
 * Log in again in its menu. A login under way or failed shows under the row.
 */
function ServerRow({
  server,
  busy,
  finishing,
  loginFailure,
  onLogin,
  onFinish,
  onEnabled,
  onRemove,
}: {
  readonly server: McpServer;
  readonly busy: boolean;
  readonly finishing: boolean;
  readonly loginFailure: string | null;
  readonly onLogin: () => void;
  readonly onFinish: (address: string) => void;
  readonly onEnabled: (enabled: boolean) => void;
  readonly onRemove: () => void;
}) {
  const login = loginAction(server, loginFailure);
  return (
    <li className={LIST_ITEM}>
      <ServerFacts server={server} />
      <fieldset
        aria-label={mcpServersText("controls", { name: server.name })}
        className={cn("ms-auto", CONTROL_COLUMNS)}
      >
        <div className="flex justify-end">
          {login === "log-in" ? (
            <Button disabled={busy} onClick={onLogin} size="sm">
              {mcpServersText("logIn")}
            </Button>
          ) : login === "log-in-again" ? (
            <DropdownMenu>
              <DropdownMenuTrigger
                render={
                  <Button
                    aria-label={mcpServersText("moreActions", { name: server.name })}
                    disabled={busy}
                    size="icon-sm"
                    variant="ghost"
                  />
                }
              >
                <EllipsisIcon aria-hidden="true" />
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end" className="w-auto min-w-40">
                <DropdownMenuItem onClick={onLogin}>
                  {mcpServersText("logInAgain")}
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          ) : null}
        </div>
        <Button
          aria-label={mcpServersText("removeName", { name: server.name })}
          className="text-destructive hover:text-destructive"
          disabled={busy}
          onClick={onRemove}
          size="icon-sm"
          variant="ghost"
        >
          <Trash2Icon aria-hidden="true" />
        </Button>
        <Switch
          aria-label={mcpServersText("enabled", { name: server.name })}
          checked={server.enabled}
          disabled={busy}
          onCheckedChange={onEnabled}
        />
      </fieldset>
      {server.login?.state === "waiting" ? (
        <WaitingLogin
          finishing={finishing}
          onFinish={onFinish}
          paste={server.login.paste}
          server={server.name}
          url={server.login.url}
        />
      ) : null}
      {loginFailure === null ? null : (
        // omp's words may hold a URL with no break in it: they wrap anywhere rather than widen the row.
        <p className="basis-full text-muted-foreground text-xs wrap-anywhere">
          {mcpServersText("loginFailed", { reason: loginFailure })}
        </p>
      )}
    </li>
  );
}

function Field({
  label,
  hint,
  children,
}: {
  readonly label: string;
  readonly hint?: string;
  readonly children: (id: string) => React.ReactNode;
}) {
  const id = `mcp-add-${label.replaceAll(/\W+/gu, "-").toLowerCase()}`;
  return (
    <div className="flex flex-col gap-1.5">
      <Label htmlFor={id}>{label}</Label>
      {children(id)}
      {hint === undefined ? null : <span className="text-muted-foreground text-xs">{hint}</span>}
    </div>
  );
}

type FormFieldsProps = {
  readonly form: McpServerForm;
  readonly set: (patch: Partial<McpServerForm>) => void;
};

/** The fields of a server started by a command. */
function StdioFields({ form, set }: FormFieldsProps) {
  return (
    <>
      <Field label={mcpServersText("command")}>
        {(id) => (
          <Input
            autoComplete="off"
            className="font-mono"
            id={id}
            onChange={(e) => set({ command: e.target.value })}
            // i18n-ignore: a command sample
            placeholder="npx"
            value={form.command}
          />
        )}
      </Field>
      <Field hint={mcpServersText("argsHint")} label={mcpServersText("argsLabel")}>
        {(id) => (
          <Input
            autoComplete="off"
            className="font-mono"
            id={id}
            onChange={(e) => set({ args: e.target.value })}
            // i18n-ignore: a command sample
            placeholder="-y @scope/server"
            value={form.args}
          />
        )}
      </Field>
      <Field label={mcpServersText("cwdLabel")}>
        {(id) => (
          <Input
            autoComplete="off"
            className="font-mono"
            id={id}
            onChange={(e) => set({ cwd: e.target.value })}
            placeholder={mcpServersText("cwdPlaceholder")}
            value={form.cwd}
          />
        )}
      </Field>
      <Field hint={mcpServersText("envHint")} label={mcpServersText("envLabel")}>
        {(id) => (
          <Textarea
            autoComplete="off"
            className="min-h-16 font-mono"
            id={id}
            onChange={(e) => set({ env: e.target.value })}
            value={form.env}
          />
        )}
      </Field>
    </>
  );
}

/** The fields of a server reached at a URL. */
function HttpFields({ form, set }: FormFieldsProps) {
  return (
    <>
      {/* i18n-ignore: the same word in French */}
      <Field label="URL">
        {(id) => (
          <Input
            autoComplete="off"
            className="font-mono"
            id={id}
            onChange={(e) => set({ url: e.target.value })}
            // i18n-ignore: a URL sample
            placeholder="https://example.com/mcp"
            value={form.url}
          />
        )}
      </Field>
      <Field hint={mcpServersText("headersHint")} label={mcpServersText("headersLabel")}>
        {(id) => (
          <Textarea
            autoComplete="off"
            className="min-h-16 font-mono"
            id={id}
            onChange={(e) => set({ headers: e.target.value })}
            value={form.headers}
          />
        )}
      </Field>
      <Field hint={mcpServersText("tokenHint")} label={mcpServersText("tokenLabel")}>
        {(id) => (
          <Input
            autoComplete="off"
            id={id}
            onChange={(e) => set({ token: e.target.value })}
            type="password"
            value={form.token}
          />
        )}
      </Field>
    </>
  );
}

/** The add form: a server started by a command, or reached at a URL. */
function AddServerDialog({
  open,
  onOpenChange,
  adding,
  failure,
  onAdd,
}: {
  readonly open: boolean;
  readonly onOpenChange: (open: boolean) => void;
  readonly adding: boolean;
  readonly failure: string | null;
  readonly onAdd: (form: McpServerForm) => string | null;
}) {
  const [form, setForm] = useState<McpServerForm>(EMPTY_MCP_SERVER_FORM);
  const [refusal, setRefusal] = useState<string | null>(null);
  const { vocab } = useContext(MainModel);
  const set = (patch: Partial<McpServerForm>) => setForm((f) => ({ ...f, ...patch }));
  const stdio = form.transport === "stdio";
  const commandLook = stdio ? "default" : "outline";
  const urlLook = stdio ? "outline" : "default";
  return (
    <Dialog
      onOpenChange={(next) => {
        if (!next) {
          setForm(EMPTY_MCP_SERVER_FORM);
          setRefusal(null);
        }
        onOpenChange(next);
      }}
      open={open}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{mcpServersText("addTitle")}</DialogTitle>
          <DialogDescription>
            {mcpServersText("addDescription", {
              session: word(vocab, "session"),
              Sessions: word(vocab, "session", { many: true, sentence: true }),
            })}
          </DialogDescription>
        </DialogHeader>
        <form
          className="flex flex-col gap-3"
          id="add-mcp-server"
          onSubmit={(e) => {
            e.preventDefault();
            setRefusal(onAdd(form));
          }}
        >
          <Field label={mcpServersText("nameLabel")}>
            {(id) => (
              <Input
                autoComplete="off"
                id={id}
                onChange={(e) => set({ name: e.target.value })}
                // i18n-ignore: a server name sample
                placeholder="docs"
                value={form.name}
              />
            )}
          </Field>
          <fieldset className="m-0 flex min-w-0 gap-2 border-0 p-0">
            <legend className="sr-only">{mcpServersText("reached")}</legend>
            <Button
              aria-pressed={stdio}
              onClick={() => set({ transport: "stdio" })}
              size="sm"
              type="button"
              variant={commandLook}
            >
              {mcpServersText("command")}
            </Button>
            <Button
              aria-pressed={!stdio}
              onClick={() => set({ transport: "http" })}
              size="sm"
              type="button"
              variant={urlLook}
            >
              {/* i18n-ignore: the same word in French */}
              URL
            </Button>
          </fieldset>
          {stdio ? <StdioFields form={form} set={set} /> : <HttpFields form={form} set={set} />}
          {(refusal ?? failure) ? (
            <Callout title={mcpServersText("notAdded")} tone="fault">
              {refusal ?? failure}
            </Callout>
          ) : null}
        </form>
        <DialogFooter>
          <Button onClick={() => onOpenChange(false)} type="button" variant="outline">
            {mcpServersText("cancel")}
          </Button>
          <Button disabled={adding} form="add-mcp-server" type="submit">
            {mcpServersText("add")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function McpServers() {
  const page = useMcpServersPage(openLoginTab);
  const { busy, failure, servers } = page;
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<McpServer | null>(null);
  const managed = servers?.filter((s) => s.managed) ?? [];
  const others = servers?.filter((s) => !s.managed) ?? [];
  const { vocab } = useContext(MainModel);
  const session = word(vocab, "session");
  const Sessions = word(vocab, "session", { many: true, sentence: true });
  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <p className="max-w-[65ch] text-pretty text-muted-foreground text-sm">
          {mcpServersText("intro", { session, sessions: word(vocab, "session", { many: true }) })}
        </p>
        <Button
          onClick={() => {
            page.clearFailure();
            setAdding(true);
          }}
          size="sm"
        >
          <PlusIcon aria-hidden="true" />
          {mcpServersText("add")}
        </Button>
      </div>
      {failure === null || adding ? null : (
        <Callout title={mcpServersText("notDone")} tone="fault">
          {failure}
        </Callout>
      )}
      {page.readError !== null ? (
        <Callout title={mcpServersText("notRead")} tone="fault">
          {page.readError}
        </Callout>
      ) : servers === undefined ? (
        <p className="text-muted-foreground text-sm">{mcpServersText("asking")}</p>
      ) : (
        <>
          {managed.length === 0 ? null : (
            <section aria-labelledby="mcp-overlord" className="flex flex-col gap-2">
              <h3 className={PART_HEADING} id="mcp-overlord">
                {/* i18n-ignore: a product name */}
                Overlord
              </h3>
              <ul aria-label={mcpServersText("managedList")} className={ROW_LIST}>
                {managed.map((server) => (
                  <ManagedRow key={server.name} server={server} />
                ))}
              </ul>
            </section>
          )}
          <section aria-labelledby="mcp-others" className="flex flex-col gap-2">
            <h3 className={PART_HEADING} id="mcp-others">
              {mcpServersText("others")}
            </h3>
            {others.length === 0 ? (
              <p className="px-1 text-muted-foreground text-sm">{mcpServersText("noOther")}</p>
            ) : (
              <ul aria-label={mcpServersText("othersList")} className={ROW_LIST}>
                {others.map((server) => (
                  <ServerRow
                    busy={busy}
                    finishing={page.finishing}
                    key={server.name}
                    loginFailure={page.loginFailure(server)}
                    onEnabled={(enabled) => page.setEnabled(server.name, enabled)}
                    onFinish={(address) => page.finish(server.name, address)}
                    onLogin={() => page.login(server)}
                    onRemove={() => setRemoving(server)}
                    server={server}
                  />
                ))}
              </ul>
            )}
          </section>
        </>
      )}
      <AddServerDialog
        adding={page.adding}
        failure={failure}
        onAdd={(form) => {
          const made = mcpServerBody(form);
          if ("error" in made) {
            return made.error;
          }
          page.add(made.body, () => setAdding(false));
          return null;
        }}
        onOpenChange={setAdding}
        open={adding}
      />
      <AlertDialog onOpenChange={(open) => !open && setRemoving(null)} open={removing !== null}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>
              {mcpServersText("removeTitle", { name: removing?.name ?? "" })}
            </AlertDialogTitle>
            <AlertDialogDescription>
              {mcpServersText("removeDescription", { session, Sessions })}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{mcpServersText("cancel")}</AlertDialogCancel>
            <Button
              onClick={() => {
                if (removing !== null) {
                  page.remove(removing.name);
                }
                setRemoving(null);
              }}
              variant="destructive"
            >
              {mcpServersText("remove")}
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </div>
  );
}
