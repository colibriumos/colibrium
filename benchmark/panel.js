
// Same HTML and update workload in all layouts. Values are synthetic.
function drawPanels(first, count, standalone) {
  const colors = ["#ffae94","#9cbeff","#b4e5c3","#fce59d","#d6b5ff","#ffa1be","#a6ddf3"];
  const icons = [
    "M5 6l6 6-6 6m8 0h6", "M3 6h7l2 2h9v12H3z", "M3 12h18M12 3C0 15 12 27 12 21C24 9 12-3 12 3M12 3a9 9 0 1 1 0 18a9 9 0 1 1 0-18",
    "M4 4h16v16H4ZM4 10h16M9 2v4m6-4v4", "M3 8h18M3 16h18M9 5v6m6 2v6",
    "M3 19l6-9 4 5 3-3 5 7H3ZM17 6h.1", "M4 5h16v11H9l-5 4z",
  ];
  const icon = i => `<span class="icon" style="--tint:${colors[i]}"><svg width="32" height="32" viewBox="0 0 24 24">
    <path d="${icons[i]}" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.7"/></svg></span>`;
  const titles = ["Processor","Memory","Disk I/O","Graphics","Battery","Download","Upload","Latency","Storage","Signal"];
  const units = ["%"," GB"," MB/s","%","%"," Mbps"," Mbps"," ms"," GB","%"];
  for (let i=first; i<first+count; i++) {
    const el = document.createElement("section");
    el.className = "fixture " + (["bar","dock","note"][i] || "tile");
    const [x,y,w,h] = geometry[i];
    el.style.cssText = standalone ? "inset:0" : `left:${x}px;top:${y}px;width:${w}px;height:${h}px`;
    document.body.append(el);
    if (i===0) {
      el.innerHTML = '<b>Colibrium</b>　01　02　03　04 <small class="push">Desktop</small><time></time>';
      const tick = () => el.lastChild.textContent = new Date().toTimeString().slice(0,8);
      tick();
      setInterval(tick,1000);
    } else if (i===1) {
      el.innerHTML = icons.map((_,index)=>icon(index)).join("");
    } else if (i===2) {
      el.innerHTML = icon(6) + "<div><b>Desktop preview</b><small>Measuring WebKit memory usage</small></div>";
    } else {
      const k=i-3;
      const wave = n => Math.sin(n*.31+k)*13 + Math.cos(n*.72-k)*7;
      el.innerHTML = `<header><small>${titles[k]}</small><b></b></header>
        <svg width="312" height="76"><path stroke="${colors[k%7]}" stroke-width="3" fill="none"/></svg>`;
      const tick = () => {
        const t = Math.floor(Date.now()/1000);
        el.querySelector("b").textContent = Math.round(40+wave(t))+units[k];
        const path = Array.from({length:53}, (_,j)=>`${6*j},${Math.round(38-wave(t-52+j))}`);
        el.querySelector("path").setAttribute("d","M"+path.join(" L"));
      };
      tick();
      setInterval(tick,1000);
    }
  }
}
