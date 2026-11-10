import { Component, type ErrorInfo, type ReactNode } from "react";
import { CircleAlert } from "lucide-react";
import i18n from "@/i18n";
import Button from "@/components/Button";

interface Props {
  children: ReactNode;
}

interface State {
  error: Error | null;
}

/**
 * Keeps a render failure from blanking the window: it names the failure and
 * offers a retry without discarding the user's data.
 */
export default class AppErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("render failed", error, info.componentStack);
  }

  render() {
    if (!this.state.error) return this.props.children;
    return (
      <div className="page centered-state" role="alert">
        <CircleAlert size={28} />
        <h1>{i18n.t("errors.crashTitle")}</h1>
        <p>{i18n.t("errors.crashBody")}</p>
        <p className="muted">{this.state.error.message}</p>
        <div className="state-actions">
          <Button
            type="button"
            variant="primary"
            onClick={() => this.setState({ error: null })}
          >
            {i18n.t("common.retry")}
          </Button>
          <Button
            type="button"
            variant="ghost"
            onClick={() => window.location.reload()}
          >
            {i18n.t("errors.reload")}
          </Button>
        </div>
      </div>
    );
  }
}
