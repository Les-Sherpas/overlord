import type { Meta, StoryObj } from "@storybook/react-vite";
import { Badge } from "@/components/ui/badge";
import {
  Table,
  TableBody,
  TableCaption,
  TableCell,
  TableFooter,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";

const RUNS = [
  { duration: "1m 12s", id: "deploy-web", label: "Passing", tone: "ok" },
  { duration: "2m 40s", id: "lint-api", label: "Waiting", tone: "warn" },
  { duration: "0m 11s", id: "e2e-chat", label: "Failed", tone: "destructive" },
] as const;

const meta = {
  title: "UI/Table",
  component: Table,
} satisfies Meta<typeof Table>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Facts compared across rows: ids in mono, durations right-aligned in tabular digits. */
export const Default: Story = {
  render: (args) => (
    <Table {...args}>
      <TableCaption>Recent runs</TableCaption>
      <TableHeader>
        <TableRow>
          <TableHead>Job</TableHead>
          <TableHead>Status</TableHead>
          <TableHead className="text-right">Duration</TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {RUNS.map((run) => (
          <TableRow key={run.id}>
            <TableCell className="font-mono">{run.id}</TableCell>
            <TableCell>
              <Badge variant={run.tone}>{run.label}</Badge>
            </TableCell>
            <TableCell className="text-right tabular-nums">{run.duration}</TableCell>
          </TableRow>
        ))}
      </TableBody>
      <TableFooter>
        <TableRow>
          <TableCell colSpan={2}>Total</TableCell>
          <TableCell className="text-right tabular-nums">4m 03s</TableCell>
        </TableRow>
      </TableFooter>
    </Table>
  ),
};
