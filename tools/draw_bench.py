#!/usr/bin/env python3
"""Main-thread cost of presenting a CPU-decoded VideoFrame, per strategy and
size, in headless Chrome on the host GPU. Each strategy draws one I420 frame
per animation frame for N frames; the main thread's busy time per frame comes
from CDP Performance.getMetrics (TaskDuration) around the run, so work Chrome
does off the main thread (and work it does on it inside promise callbacks) is
told apart from wall time.

Strategies: canvas2d drawImage(frame); canvas2d drawImage after
createImageBitmap(frame); WebGL2 texImage2D(frame) + a quad; WebGPU
copyExternalImageToTexture(frame) + a blit; and the same drawImage from a
worker onto an OffscreenCanvas (the main thread only posts the frame).
"""

import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import browser_repro as br  # beside this file, found through the path above
import harness_log

# The page's lines (`br.Page.note`) go through the harness logger.
harness_log.setup()

# Usage: tools/draw_bench.py OUT_DIR [chrome flags...]; the default flags
# take the host GPU in headless Chrome.
OUT = sys.argv[1] if len(sys.argv) > 1 else "draw-bench-out"
os.makedirs(OUT, exist_ok=True)
flags = sys.argv[2:] or ["--use-angle=gl-egl", "--ignore-gpu-blocklist"]
argv = (
    [
        "google-chrome",
        "--no-sandbox",
        "--no-first-run",
        "--remote-debugging-pipe",
        "--user-data-dir=" + os.path.join(OUT, "profile"),
        "--headless=new",
        "--window-size=3900,2300",
        "--enable-unsafe-webgpu",
    ]
    + flags
    + ["about:blank"]
)
# Chrome's own output for the whole run; handed to the child, closed with
# the process.
cdp = br.Cdp(argv, open(os.path.join(OUT, "chrome.log"), "w"))  # noqa: SIM115
page = br.Page(cdp, os.path.join(OUT, "console.log"))
page.call("Performance.enable")
page.navigate("about:blank")

SETUP = r"""
(() => {
  window.B = {};
  B.frames = (w, h, n) => {
    const planes = new Uint8Array(w * h * 3 / 2);
    for (let i = 0; i < planes.length; i++) planes[i] = (i * 7 + (i >> 10)) & 255;
    const out = [];
    for (let i = 0; i < n; i++) out.push(new VideoFrame(planes, { format: 'I420', codedWidth: w, codedHeight: h, timestamp: i }));
    return out;
  };
  B.raf = () => new Promise((r) => requestAnimationFrame(r));
  B.canvas = (w, h) => { const c = document.createElement('canvas'); c.width = w; c.height = h; c.style.width = '640px'; document.body.appendChild(c); return c; };
  B.workerSrc = `
    let ctx = null, n = 0;
    onmessage = (e) => {
      if (e.data.canvas) { ctx = e.data.canvas.getContext('2d'); return; }
      const f = e.data.frame; ctx.drawImage(f, 0, 0); f.close(); n++;
      if (e.data.last) postMessage({ done: n });
    };`;
})()
"""
page.evaluate(SETUP)

STRATEGIES = {
    "canvas2d_drawImage": r"""
      async (w, h, n) => {
        const c = B.canvas(w, h), ctx = c.getContext('2d'); const frames = B.frames(w, h, n);
        await B.raf(); const t0 = performance.now();
        for (const f of frames) { ctx.drawImage(f, 0, 0); f.close(); await B.raf(); }
        const t = performance.now() - t0; c.remove(); return t;
      }""",
    "canvas2d_imageBitmap": r"""
      async (w, h, n) => {
        const c = B.canvas(w, h), ctx = c.getContext('2d'); const frames = B.frames(w, h, n);
        await B.raf(); const t0 = performance.now();
        for (const f of frames) { const bm = await createImageBitmap(f); f.close(); ctx.drawImage(bm, 0, 0); bm.close(); await B.raf(); }
        const t = performance.now() - t0; c.remove(); return t;
      }""",
    "webgl2_texImage2D": r"""
      async (w, h, n) => {
        const c = B.canvas(w, h), gl = c.getContext('webgl2', { alpha: false, antialias: false }); const frames = B.frames(w, h, n);
        const vs = '#version 300 es\nin vec2 p; out vec2 t; void main(){ t = vec2(p.x*0.5+0.5, 0.5-p.y*0.5); gl_Position = vec4(p,0,1); }';
        const fs = '#version 300 es\nprecision mediump float; in vec2 t; uniform sampler2D s; out vec4 o; void main(){ o = texture(s, t); }';
        const sh = (ty, src) => { const x = gl.createShader(ty); gl.shaderSource(x, src); gl.compileShader(x); return x; };
        const prog = gl.createProgram(); gl.attachShader(prog, sh(gl.VERTEX_SHADER, vs)); gl.attachShader(prog, sh(gl.FRAGMENT_SHADER, fs)); gl.linkProgram(prog); gl.useProgram(prog);
        const buf = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, buf); gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1,-1, 1,-1, -1,1, 1,1]), gl.STATIC_DRAW);
        const loc = gl.getAttribLocation(prog, 'p'); gl.enableVertexAttribArray(loc); gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);
        const tex = gl.createTexture(); gl.bindTexture(gl.TEXTURE_2D, tex);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
        gl.viewport(0, 0, w, h);
        await B.raf(); const t0 = performance.now();
        for (const f of frames) { gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, f); f.close(); gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4); await B.raf(); }
        const t = performance.now() - t0; c.remove(); return t;
      }""",
    "webgpu_copyExternalImage": r"""
      async (w, h, n) => {
        if (!navigator.gpu) return -1;
        const adapter = await navigator.gpu.requestAdapter(); if (!adapter) return -2;
        const device = await adapter.requestDevice();
        const c = B.canvas(w, h), gctx = c.getContext('webgpu'); const fmt = navigator.gpu.getPreferredCanvasFormat();
        gctx.configure({ device, format: fmt, usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.COPY_DST });
        const tex = device.createTexture({ size: [w, h], format: 'rgba8unorm', usage: GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST | GPUTextureUsage.RENDER_ATTACHMENT });
        const code = `@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f { var p = array<vec2f,3>(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3)); return vec4f(p[i],0,1); }
          @group(0) @binding(0) var s: sampler; @group(0) @binding(1) var t: texture_2d<f32>;
          @fragment fn fs(@builtin(position) pos: vec4f) -> @location(0) vec4f { return textureSample(t, s, pos.xy / vec2f(${w}.0, ${h}.0)); }`;
        const mod = device.createShaderModule({ code });
        const pipe = device.createRenderPipeline({ layout: 'auto', vertex: { module: mod, entryPoint: 'vs' }, fragment: { module: mod, entryPoint: 'fs', targets: [{ format: fmt }] } });
        const bind = device.createBindGroup({ layout: pipe.getBindGroupLayout(0), entries: [{ binding: 0, resource: device.createSampler() }, { binding: 1, resource: tex.createView() }] });
        const frames = B.frames(w, h, n);
        await B.raf(); const t0 = performance.now();
        for (const f of frames) {
          device.queue.copyExternalImageToTexture({ source: f }, { texture: tex }, [w, h]); f.close();
          const enc = device.createCommandEncoder();
          const pass = enc.beginRenderPass({ colorAttachments: [{ view: gctx.getCurrentTexture().createView(), loadOp: 'clear', storeOp: 'store' }] });
          pass.setPipeline(pipe); pass.setBindGroup(0, bind); pass.draw(3); pass.end(); device.queue.submit([enc.finish()]);
          await B.raf();
        }
        const t = performance.now() - t0; c.remove(); device.destroy(); return t;
      }""",
    "worker_offscreen_drawImage": r"""
      async (w, h, n) => {
        const c = B.canvas(w, h); const off = c.transferControlToOffscreen();
        const worker = new Worker(URL.createObjectURL(new Blob([B.workerSrc], { type: 'text/javascript' })));
        worker.postMessage({ canvas: off }, [off]);
        const frames = B.frames(w, h, n);
        await B.raf(); const t0 = performance.now();
        const done = new Promise((r) => { worker.onmessage = (e) => r(e.data.done); });
        for (let i = 0; i < frames.length; i++) { const f = frames[i]; worker.postMessage({ frame: f, last: i === frames.length - 1 }, [f]); await B.raf(); }
        await done;
        const t = performance.now() - t0; worker.terminate(); c.remove(); return t;
      }""",
}


def metrics():
    return {
        m["name"]: m["value"]
        for m in page.call("Performance.getMetrics")["metrics"]
    }


results = {}
N = 90
for size in [(1280, 800), (1920, 1080), (2560, 1440), (3840, 2160)]:
    w, h = size
    label = f"{w}x{h}"
    for name, fn in STRATEGIES.items():
        js = f"({fn})({w}, {h}, {N})"
        m0 = metrics()
        wall = page.evaluate(js, await_promise=True, timeout=120)
        m1 = metrics()
        if wall is None or wall < 0:
            results[f"{label} {name}"] = f"unavailable ({wall})"
            continue
        task = (m1["TaskDuration"] - m0["TaskDuration"]) * 1000 / N
        script = (m1["ScriptDuration"] - m0["ScriptDuration"]) * 1000 / N
        row = {
            "wall_ms_per_frame": round(wall / N, 2),
            "main_thread_ms_per_frame": round(task, 2),
            "script_ms_per_frame": round(script, 2),
        }
        results[f"{label} {name}"] = row
        print(
            f"{label:<10} {name:<28} wall {wall / N:6.2f}  main-thread {task:6.2f}  script {script:6.2f}  ms/frame",
            flush=True,
        )
with open(os.path.join(OUT, "results.json"), "w") as f:
    json.dump(results, f, indent=1)
cdp.close()
