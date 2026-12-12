/** What sets adding another passkey (signed in) apart from creating the first one (signed out, with the setup token). */
export type PasskeyMode = {
  readonly step: "add" | "enroll";
  readonly title: string;
  readonly action: string;
  readonly description: string;
  /** The sign-in a refusal sends the owner to: a fresh one for a session too old to add a passkey. */
  readonly signIn: { readonly label: string; readonly fresh: boolean };
  /** The setup token is asked for, and the footer points a browser that already has a passkey to the sign-in. */
  readonly firstPasskey: boolean;
};

export const ADD_PASSKEY: PasskeyMode = {
  action: "Add a passkey",
  description:
    "Your browser asks where to save the new passkey: this device, or a phone nearby (choose the phone option to add your phone).",
  firstPasskey: false,
  signIn: { fresh: true, label: "Sign in again" },
  step: "add",
  title: "Add a passkey",
};

export const FIRST_PASSKEY: PasskeyMode = {
  action: "Create a passkey",
  description: "Your browser asks you to create a passkey, then you sign in with it once.",
  firstPasskey: true,
  signIn: { fresh: false, label: "Sign in" },
  step: "enroll",
  title: "Create your first passkey",
};
