
// A rolling sample of WebKit callbacks. These are not a count of monitor flips.
{
  const times = [];
  function sample(now) {
    times.push(now);
    const elapsed = now - times[0];
    if (elapsed >= 2000) {
      const deltas = times.slice(1).map((t,i) => t-times[i]).sort((a,b)=>a-b);
      document.title = `frames ${deltas.length} ${elapsed} ${deltas[Math.floor(.95*deltas.length)]} ${Math.round(now)}`;
      times.splice(0, times.length-1);
    }
    requestAnimationFrame(sample);
  }
  requestAnimationFrame(sample);
}
