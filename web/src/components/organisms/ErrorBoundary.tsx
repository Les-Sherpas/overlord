import { Component, type ErrorInfo, type ReactNode } from "react";
import { ErrorFallback } from "@/components/molecules/ErrorFallback";

interface Props {
  label?: string;
  children: ReactNode;
  /** A region's own recovery, or null when the failed region is optional. */
  fallback?: ReactNode;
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
    const { label, children, fallback } = this.props;
    if (error === null) return children;
    if (fallback !== undefined) return fallback;
    return (
      <ErrorFallback
        error={error}
        onRetry={this.reset}
        title={label === undefined ? "Something went wrong" : `The ${label} failed to load`}
      />
    );
  }
}
