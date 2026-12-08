import { Component, type ErrorInfo, type ReactNode } from "react";
import i18n from "@/i18n";
import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import WindowCaptionButtons from "@/components/WindowCaptionButtons";
import WindowDragStrip from "@/components/WindowDragStrip";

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
      <div className="crash-page">
        <WindowDragStrip />
        <WindowCaptionButtons />
        <div className="crash-panel" role="alert">
          <span className="empty-state-illustration" aria-hidden="true">
            <BrandIllustration kind="error" />
          </span>
          <h1 className="crash-title">{i18n.t("errors.crashTitle")}</h1>
          <p className="crash-body">{i18n.t("errors.crashBody")}</p>
          <p className="crash-detail">{this.state.error.message}</p>
          <div className="crash-actions">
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
      </div>
    );
  }
}
