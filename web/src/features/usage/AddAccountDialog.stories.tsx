import type { MimicAccounts, SignInStep } from "@overlord/core/usage/accounts";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { fn } from "storybook/test";
import { AddAccountDialog } from "./AddAccountDialog";

/** The Usage panel's account controls at sign-in step `signIn`, every action a spy. */
function accounts(signIn: SignInStep, over: Partial<MimicAccounts> = {}): MimicAccounts {
  return {
    busy: false,
    closeSignIn: fn(),
    failure: null,
    finishSignIn: fn(),
    finishing: false,
    labels: new Map(),
    openSignIn: fn(),
    order: null,
    remove: fn(),
    rename: fn(),
    reorder: fn(),
    setEnabled: fn(),
    signIn,
    signInFailure: null,
    startSignIn: fn(),
    starting: false,
    ...over,
  };
}

const meta = {
  title: "Organisms/Usage/AddAccountDialog",
  component: AddAccountDialog,
  args: { accounts: accounts({ step: "start" }) },
} satisfies Meta<typeof AddAccountDialog>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Opened: the button that opens the sign-in page in a new tab. */
export const Start: Story = {};

/** The sign-in page opened: paste its code, name the account. */
export const Code: Story = {
  args: { accounts: accounts({ step: "code", url: "https://claude.example/oauth/authorize" }) },
};

/** A code that does not fit. */
export const Refused: Story = {
  args: {
    accounts: accounts(
      { step: "code", url: "https://claude.example/oauth/authorize" },
      { signInFailure: "Paste the whole code, with the part after #." },
    ),
  },
};

/** Mimic adding the account. */
export const Finishing: Story = {
  args: {
    accounts: accounts(
      { step: "code", url: "https://claude.example/oauth/authorize" },
      { finishing: true },
    ),
  },
};

/** The same in the dark. */
export const Dark: Story = { ...Code, globals: { theme: "dark" } };
