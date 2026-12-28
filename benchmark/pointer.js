
// Sweep a synthetic pointer across the screen so the cost of interaction is
// repeatable. This exercises the page, not input delivery from the compositor.
{
  let step = 0;
  setInterval(() => {
    const t = step++ / 90 * Math.PI;
    document.dispatchEvent(new PointerEvent("pointermove", {
      clientX: innerWidth * (.5 + .45 * Math.sin(t)),
      clientY: innerHeight * (.5 + .4 * Math.sin(t * 1.7)),
    }));
  }, 16);
}
