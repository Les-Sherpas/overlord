import { NO_VOCAB } from "@overlord/api/vocab";
import { TASK_STATUSES } from "@overlord/core/sessions/taskStatus";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { TaskConditionLine, TaskStatusChip } from "./TaskStatusChip";

const meta = {
  title: "Molecules/Sessions/TaskStatusChip",
  component: TaskStatusChip,
  args: {
    status: { condition: null, detail: "Waiting on the merge of #306.", key: "merge" },
    vocab: NO_VOCAB,
  },
} satisfies Meta<typeof TaskStatusChip>;

export default meta;
type Story = StoryObj<typeof meta>;

/** One status: its tone, icon and short word; the full status and the wait's sentence on hover. */
export const Default: Story = {};

/** Every status the Tasks column says, in its sort order; "working" draws the live dot instead of an icon. */
export const EveryStatus: Story = {
  render: ({ vocab }) => (
    <div className="flex max-w-md flex-wrap gap-2">
      {TASK_STATUSES.map((key) => (
        <TaskStatusChip key={key} status={{ condition: null, detail: null, key }} vocab={vocab} />
      ))}
    </div>
  ),
};

/** Beside the chip, what ends the wait: plain words, a probe's description on hover, a ticket it waits behind. */
export const WithCondition: Story = {
  render: ({ vocab }) => (
    <div className="flex w-72 flex-col gap-2">
      <div className="flex flex-col items-start gap-0.5">
        <TaskStatusChip status={{ condition: null, detail: null, key: "merge" }} vocab={vocab} />
        <TaskConditionLine
          condition={{
            actor: "pr",
            hint: null,
            stuck: null,
            text: "Waits for PR #306 on overlord to merge",
            ticket: null,
          }}
          ticketLink={() => ({ follow: () => undefined, href: "#" })}
        />
      </div>
      <div className="flex flex-col items-start gap-0.5">
        <TaskStatusChip
          status={{ condition: null, detail: null, key: "condition" }}
          vocab={vocab}
        />
        <TaskConditionLine
          condition={{
            actor: "other",
            hint: "Exits 0 once the nightly build is green.",
            stuck: null,
            text: "Waits until nightly-green ran",
            ticket: null,
          }}
          ticketLink={() => ({ follow: () => undefined, href: "#" })}
        />
      </div>
      <div className="flex flex-col items-start gap-0.5">
        <TaskStatusChip status={{ condition: null, detail: null, key: "task" }} vocab={vocab} />
        <TaskConditionLine
          condition={{
            actor: "task",
            hint: null,
            stuck: null,
            text: "Waits for task “port-the-queue” to close",
            ticket: "port-the-queue",
          }}
          ticketLink={() => ({ follow: () => undefined, href: "#" })}
        />
      </div>
    </div>
  ),
};

/** The same in the dark. */
export const EveryStatusDark: Story = { ...EveryStatus, globals: { theme: "dark" } };
