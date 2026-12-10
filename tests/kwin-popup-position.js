// Run from the repository root with node tests/kwin-popup-position.js.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");

function signal() {
    const callbacks = [];
    return {
        connect(cb) {
            callbacks.push(cb);
        },
        emit(...args) {
            for (const cb of callbacks) cb(...args);
        },
    };
}

function makeWindow({ pid, resourceClass, geometry }) {
    let current = { ...geometry };
    let writes = 0;
    const frameGeometryChanged = signal();
    const closed = signal();
    return {
        pid,
        resourceClass,
        frameGeometryChanged,
        closed,
        get frameGeometry() {
            return { ...current };
        },
        set frameGeometry(next) {
            writes += 1;
            current = { ...next };
            frameGeometryChanged.emit();
        },
        moveTo(x, y) {
            current = { ...current, x, y };
            frameGeometryChanged.emit();
        },
        get geometryWrites() {
            return writes;
        },
    };
}

const windowAdded = signal();
let screens = [
    { geometry: { x: 0, y: 0, width: 1920, height: 1080 } },
    { geometry: { x: 1920, y: 0, width: 1920, height: 1080 } },
];

const context = {
    altumflowPopupOwner: 42,
    altumflowPopupClass: "io.github.harryxu.Altumflow",
    workspace: {
        get screens() {
            return screens;
        },
        windowAdded,
        windowList() {
            return [];
        },
    },
};

const script = fs.readFileSync("src/desktop/kwin_popup.js", "utf8");
vm.runInNewContext(script, context);

// First open stays centered (no geometry write).
const first = makeWindow({
    pid: 42,
    resourceClass: "io.github.harryxu.Altumflow",
    geometry: { x: 700, y: 286, width: 520, height: 508 },
});
windowAdded.emit(first);
assert.equal(first.geometryWrites, 0, "first popup open should remain centered");

// Dragging to the second monitor records the absolute coordinates.
first.moveTo(2240, 180);
first.closed.emit();

// Other windows are ignored.
const other = makeWindow({
    pid: 99,
    resourceClass: "io.github.harryxu.Altumflow",
    geometry: { x: 10, y: 10, width: 520, height: 508 },
});
windowAdded.emit(other);
assert.equal(other.geometryWrites, 0, "windows from another process must be ignored");

// Reopening restores the last absolute position while keeping the new window size.
const second = makeWindow({
    pid: 42,
    resourceClass: "io.github.harryxu.Altumflow",
    geometry: { x: 700, y: 286, width: 600, height: 540 },
});
windowAdded.emit(second);
assert.equal(second.geometryWrites, 1, "reopened popup should restore saved position");
assert.deepEqual(second.frameGeometry, { x: 2240, y: 180, width: 600, height: 540 });
second.closed.emit();

// If the saved monitor is unplugged, fall back to centered instead of moving off-screen.
screens = [{ geometry: { x: 0, y: 0, width: 1920, height: 1080 } }];
const third = makeWindow({
    pid: 42,
    resourceClass: "io.github.harryxu.Altumflow",
    geometry: { x: 700, y: 286, width: 600, height: 540 },
});
windowAdded.emit(third);
assert.equal(third.geometryWrites, 0, "off-screen saved position should fall back to centered");
assert.deepEqual(third.frameGeometry, { x: 700, y: 286, width: 600, height: 540 });

console.log("KWin popup position checks passed");
