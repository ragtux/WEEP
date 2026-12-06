// The resize highlight's pointer: weep.css paints a line in the gaps between
// islands from one gradient fixed to the viewport at (--px, --py). This only
// keeps those two up to date, once a frame, and parks them off screen when the
// pointer leaves. Nothing here for a device without a hovering pointer.
(() => {
  if (!matchMedia('(hover: hover)').matches) return;
  const root = document.documentElement;
  let x = -999, y = -999, queued = false;
  const put = () => {
    queued = false;
    root.style.setProperty('--px', `${x}px`);
    root.style.setProperty('--py', `${y}px`);
  };
  const at = (nx, ny) => {
    x = nx; y = ny;
    if (!queued) { queued = true; requestAnimationFrame(put); }
  };
  addEventListener('pointermove', (e) => at(e.clientX, e.clientY), { passive: true });
  root.addEventListener('pointerleave', () => at(-999, -999));
})();
