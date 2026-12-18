import { SAMPLE_PROMPT } from "@overlord/api/testing/prompts";
import { sessionPromptView } from "@overlord/core/prompts/finalPrompt";
import type { Meta, StoryObj } from "@storybook/react-vite";
import {
  PromptPieceList,
  piecesWithTools,
  SizeLine,
  SourceFilter,
  ToolsLayer,
  useFilteredPieces,
} from "./PromptPieces";

const VIEW = sessionPromptView(SAMPLE_PROMPT);

/** The parts as the Prompt tab composes them: size, the Show filter, the pieces it keeps, the tools folded. */
function Composed() {
  const pieces = piecesWithTools(VIEW);
  const { filter, shown } = useFilteredPieces(pieces);
  const kept = new Set(shown);
  return (
    <>
      <div className="flex flex-col gap-2 border-b border-border px-3 py-2">
        <SizeLine text={VIEW.text} />
        <SourceFilter filter={filter} pieces={pieces} />
      </div>
      <PromptPieceList pieces={VIEW.pieces.filter((piece) => kept.has(piece))} />
      <ToolsLayer title="Tools offered" tools={VIEW.tools.filter((piece) => kept.has(piece))} />
    </>
  );
}

const meta = {
  args: { pieces: VIEW.pieces },
  component: PromptPieceList,
  decorators: [
    (Story) => (
      <div className="w-96 rounded-md border border-border bg-card">
        <Story />
      </div>
    ),
  ],
  title: "Molecules/Prompts/PromptPieces",
} satisfies Meta<typeof PromptPieceList>;

export default meta;
type Story = StoryObj<typeof meta>;

/** In a narrow dock: each piece's source above its text. */
export const Narrow: Story = {};

/** Given the room: the source a column of its own. */
export const Wide: Story = {
  decorators: [
    (Story) => (
      <div className="w-[56rem]">
        <Story />
      </div>
    ),
  ],
};

/** The filter hides every source: says so. */
export const NothingShown: Story = { args: { pieces: [] } };

/** The parts together: the size, the Show filter, the pieces, the tools folded under one line. */
export const WithFilterAndTools: Story = { render: () => <Composed /> };

/** The same in the dark. */
export const ComposedDark: Story = { ...WithFilterAndTools, globals: { theme: "dark" } };
