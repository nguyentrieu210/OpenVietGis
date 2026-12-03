import {Component, type ReactNode} from "react";

interface PanelBoundaryProps {
  children: ReactNode;
  onRetry?: () => void;
  onDismiss?: () => void;
  renderFallback?: (retry: () => void) => ReactNode;
}

export class WorkbenchPanelBoundary extends Component<PanelBoundaryProps, {failed: boolean}> {
  state = {failed: false};

  static getDerivedStateFromError() {
    return {failed: true};
  }

  private retry = () => {
    this.props.onRetry?.();
    this.setState({failed: false});
  };

  render() {
    if (!this.state.failed) return this.props.children;
    if (this.props.renderFallback) return this.props.renderFallback(this.retry);
    return <div className="ovg-tool-error" role="alert">
      <strong>Không thể mở công cụ</strong>
      <p>Kiểm tra kết nối hoặc thử tải lại công cụ. Bản đồ và các công cụ khác vẫn hoạt động.</p>
      <button type="button" onClick={this.retry}>Thử lại</button>
      {this.props.onDismiss && <button type="button" onClick={this.props.onDismiss}>Đóng</button>}
    </div>;
  }
}
