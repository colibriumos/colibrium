// Run with: node apps/display/layout.test.js
import assert from "node:assert/strict";
import { around, beside, dropped, shape } from "./layout.js";

const wide = { name: "DP-1", x: 0, y: 0, w: 2560, h: 1440 };
const small = { name: "HDMI-A-2", x: 2560, y: 0, w: 1920, h: 1080 };

// A scaled monitor takes less room, a turned one stands on its side.
assert.deepEqual(shape({ name: "a", x: 0, y: 0, width: 3840, height: 2160, scale: 1.5 }), { name: "a", x: 0, y: 0, w: 2560, h: 1440 });
assert.deepEqual(shape({ name: "a", x: 5, y: 0, width: 1920, height: 1080, scale: 1, turned: 1 }), { name: "a", x: 5, y: 0, w: 1080, h: 1920 });
assert.deepEqual(around([wide, { ...small, x: -1920, y: 200 }]), { x: -1920, y: 0, w: 4480, h: 1440 });

assert.deepEqual(beside(small, wide, "left"), { x: -1920, y: 0 });
assert.deepEqual(beside(small, wide, "below"), { x: 0, y: 1440 });

// Let go a little off the right edge, near the top: it takes the edge and the top.
assert.deepEqual(dropped({ ...small, x: 2700, y: 60 }, [wide]), { x: 2560, y: 0 });
// Let go over the left half: it goes to the left side, and keeps its height along it.
assert.deepEqual(dropped({ ...small, x: -1700, y: 600 }, [wide]), { x: -1920, y: 600 });
// Near the bottom its bottom edge lines up, and near the middle it centres.
assert.deepEqual(dropped({ ...small, x: 2600, y: 300 }, [wide]), { x: 2560, y: 360 });
assert.deepEqual(dropped({ ...small, x: 2600, y: 200 }, [wide]), { x: 2560, y: 180 });
// Let go under it: below, left edges in line.
assert.deepEqual(dropped({ ...small, x: 100, y: 1500 }, [wide]), { x: 0, y: 1440 });
// It never comes to rest on top of a third monitor.
const third = { name: "DP-3", x: 2560, y: 0, w: 1920, h: 1080 };
const rest = dropped({ ...small, x: 2600, y: 10 }, [wide, third]);
assert.ok(rest && ![wide, third].some(each => rest.x < each.x + each.w && each.x < rest.x + small.w && rest.y < each.y + each.h && each.y < rest.y + small.h));
assert.equal(dropped(small, []), null);
console.log("layout: ok");
