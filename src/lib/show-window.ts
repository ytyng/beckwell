import { getCurrentWindow } from '@tauri-apps/api/window';

// macOS の WKWebView は最初の描画まで白く、tauri.conf.json の backgroundColor も効かない
// (wry は WebView への背景色適用を iOS でしか行わない)。
// ウィンドウは非表示で作り、ダークの画面が描画されてから表示する
export function showWindowAfterFirstPaint() {
  requestAnimationFrame(() => requestAnimationFrame(() => getCurrentWindow().show()));
}
