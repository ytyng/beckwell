import { getCurrentWindow } from '@tauri-apps/api/window';

// macOS's WKWebView is white until the first paint, and backgroundColor in tauri.conf.json does not take effect either
// (wry applies the background color to the WebView only on iOS).
// The window is created hidden and shown after the dark screen has been painted
export function showWindowAfterFirstPaint() {
  requestAnimationFrame(() => requestAnimationFrame(() => getCurrentWindow().show()));
}
