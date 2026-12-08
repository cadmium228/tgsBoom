(async () => {
  "use strict";

  const invoke = window.__TAURI_INTERNALS__.invoke;
  let animation;
  let stage = "load";
  try {
    const bytes = await invoke("renderer_init");
    const { data, width, height, frame_step } = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes));
    if (!Number.isFinite(frame_step) || frame_step <= 0) throw new Error("Invalid frame step");
    const canvas = document.getElementById("frame");
    canvas.width = width;
    canvas.height = height;
    const context = canvas.getContext("2d", { alpha: true });
    if (!context || window.lottie?.version !== "5.12.2") throw new Error("Canvas or player unavailable");

    data.w ??= width;
    data.h ??= height;
    data.fr ??= 60;
    data.ip ??= 0;
    data.assets ??= [];
    data.layers ??= [];
    window.lottie.useWebWorker(false);
    window.lottie.installPlugin("expressions", null);
    animation = window.lottie.loadAnimation({
      renderer: "canvas", loop: false, autoplay: false, autoloadSegments: false,
      rendererSettings: { context, dpr: 1, clearCanvas: true, runExpressions: false, preserveAspectRatio: "xMidYMid meet" }
    });
    let renderFailed = false;
    await new Promise((resolve, reject) => {
      const fail = () => { renderFailed = true; reject(new Error("Invalid animation")); };
      animation.addEventListener("error", fail);
      animation.addEventListener("data_failed", fail);
      animation.addEventListener("DOMLoaded", resolve);
      // The pinned player can report a configuration error synchronously inside setupAnimation.
      animation.setupAnimation(data);
    });
    if (renderFailed || canvas.width !== width || canvas.height !== height) throw new Error("Invalid canvas");

    let grant = await invoke("renderer_ready");
    while (grant !== null) {
      stage = "draw";
      animation.goToAndStop(grant.index * frame_step, true);
      if (renderFailed) throw new Error("Frame failed");
      stage = "png";
      const blob = await new Promise(resolve => canvas.toBlob(resolve, "image/png"));
      if (!blob || blob.type !== "image/png") throw new Error("PNG unavailable");
      // The reply is the next grant, issued only after Rust has written this frame.
      grant = await invoke("renderer_frame", await blob.arrayBuffer(), { headers: { "X-Renderer-Ticket": grant.ticket } });
    }
  } catch {
    try { await invoke("renderer_fail", { stage }); } catch { /* Session already closed. */ }
  } finally {
    animation?.destroy();
  }
})();
