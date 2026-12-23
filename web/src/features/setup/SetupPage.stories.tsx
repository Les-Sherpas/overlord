import type { Meta, StoryObj } from "@storybook/react-vite";
import { withPage } from "../../../.storybook/app";
import { SetupPage } from "./SetupPage";

const check = (id: "session-host" | "models", ok: boolean, detail: string) => ({ detail, id, ok });

const NO_MODEL = {
  checks: [
    check("session-host", true, "0 session homes"),
    check("models", false, "Mimic is not set up: set mimic.url and its key"),
  ],
  mimic: "unconfigured",
  ok: false,
};

const READY = {
  checks: [check("session-host", true, "0 session homes"), check("models", true, "2 models")],
  mimic: "connected",
  mimicUrl: "http://localhost:8787",
  ok: true,
};

const meta = {
  args: { search: { project: "/perso/garden" } },
  component: SetupPage,
  decorators: [withPage],
  parameters: {
    api: {
      "GET /api/models": {
        efforts: { "mimic/claude-opus-5-5": ["steady", "deliberate"] },
        models: ["mimic/auto", "mimic/claude-opus-5-5"],
        no_tool_choice: [],
      },
      "GET /api/setup/preflight": READY,
      "GET /api/workspaces": [],
    },
  },
  title: "Pages/Setup/SetupPage",
} satisfies Meta<typeof SetupPage>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Mimic answers with its key: connected, its models one picker away, preset to mimic/auto. */
export const ModelReady: Story = {};

/** No Mimic set up: its address (prefilled) and key, and the administrator to ask when the host names one. */
export const NoModels: Story = {
  parameters: {
    api: {
      "GET /api/setup/preflight": { ...NO_MODEL, contact: "slack://user?team=T1&id=U1" },
    },
  },
};

/** Mimic set up but not answering at its address. */
export const MimicUnreachable: Story = {
  parameters: {
    api: {
      "GET /api/setup/preflight": {
        ...NO_MODEL,
        mimic: "unreachable",
        mimicUrl: "http://localhost:8787",
      },
    },
  },
};

/** Mimic answers but refuses the key it was given. */
export const MimicRefused: Story = {
  parameters: {
    api: {
      "GET /api/setup/preflight": {
        ...NO_MODEL,
        mimic: "refused",
        mimicUrl: "http://localhost:8787",
      },
    },
  },
};

/** Mimic takes its key but has no Claude account: the sign-in that connects one, in place of the key form. */
export const MimicNoAccount: Story = {
  parameters: {
    api: {
      "GET /api/setup/preflight": {
        ...NO_MODEL,
        mimic: "no-account",
        mimicUrl: "http://127.0.0.1:8080",
      },
    },
  },
};

/** Connecting fails: why, under the key. */
export const MimicConnectFailed: Story = {
  parameters: {
    api: {
      "GET /api/setup/preflight": NO_MODEL,
      "POST /api/setup/models/mimic": {
        body: { error: "Mimic unreachable at http://localhost:8787: connection refused" },
        status: 409,
      },
    },
  },
};

/** overlordd's sessions do not answer. */
export const NoSessionHost: Story = {
  parameters: {
    api: {
      "GET /api/setup/preflight": {
        checks: [
          check("session-host", false, "overlordd's sessions did not answer"),
          check("models", true, "2 models"),
        ],
        mimic: "connected",
        ok: false,
      },
    },
  },
};

/** The preflight read failed. */
export const ReadFailed: Story = {
  parameters: {
    api: { "GET /api/setup/preflight": { body: { error: "overlordd answered 503" }, status: 503 } },
  },
};
