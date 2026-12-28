# Terminal renderer lifecycle

Terminal tabs and side terminals share one WebGL budget: up to 16 contexts,
including at most four recently hidden terminals. Others use xterm's DOM renderer.
The cache avoids reallocating a context on every tab switch. Hidden terminals use
`display: none`, so xterm's IntersectionObserver pauses rendering; fitting is
skipped until shown, retaining the PTY size in the meantime.

WebGL is attached after `open()`. Activation failure leaves the DOM renderer in
place. A native `webglcontextlost` event falls back immediately instead of waiting
for the addon's three-second timeout. A lost renderer is retried only after the
terminal has been hidden and shown. Detaching explicitly releases the GPU context
before xterm is disposed. Fitting uses the current renderer's cell dimensions.

The existing 16–50 ms adaptive output buffering remains: removing it would need
measurements of full-screen redraws on both renderers. Unit tests cover budgeting,
cache reuse, context loss, fallback and failed activation. These do not establish
GPU timing or visual correctness on macOS and Windows.

Reference: https://github.com/cyberneura/astragal/tree/a6dd6df1fb47ae87e74ccb6c6e11124f1c2b5c67
(consulted 2026-12-27), adapted for @xterm/xterm 5.5 and @xterm/addon-webgl 0.18.
