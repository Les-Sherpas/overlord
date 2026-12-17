import { Component, type ErrorInfo, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { kitText } from "./kit.i18n";

interface Props {
  label?: string;
  children: ReactNode;
}

interface State {
  error: Error | null;
}

/** Isolates render errors per UI region or at the root so a malformed payload cannot blank the app. */
export class ErrorBoundary extends Component<Props, State> {
  override state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  override componentDidCatch(error: Error, info: ErrorInfo): void {
    console.error(error, info.componentStack);
  }

  private readonly reset = (): void => {
    this.setState({ error: null });
  };

  override render(): ReactNode {
    const { error } = this.state;
    const { label, children } = this.props;
    if (error === null) return children;
    return (
      <div role="alert" className="flex flex-wrap items-center gap-2 p-4 text-destructive text-sm">
        <span>
          {label === undefined
            ? kitText("somethingWrong", { message: error.message })
            : kitText("somethingWrongIn", { label, message: error.message })}
        </span>
        <Button size="sm" variant="outline" onClick={this.reset}>
          {kitText("retry")}
        </Button>
      </div>
    );
  }
}
