(() => {
    const owner = altumflowPopupOwner;
    const appId = altumflowPopupClass;
    let lastPosition = null;

    function isPopup(window) {
        return Boolean(
            window && window.pid === owner && String(window.resourceClass) === appId
        );
    }

    function isVisibleOnScreens(x, y, width, height) {
        const screens = workspace.screens;
        if (!screens || screens.length === 0) {
            return true;
        }
        const w = width > 0 ? width : 1;
        const h = height > 0 ? height : 1;
        const minOverlapX = Math.min(w, 64);
        const minOverlapY = Math.min(h, 64);
        for (let i = 0; i < screens.length; i++) {
            const area = screens[i].geometry;
            if (!area) continue;
            const overlapX = Math.min(x + w, area.x + area.width) - Math.max(x, area.x);
            const overlapY = Math.min(y + h, area.y + area.height) - Math.max(y, area.y);
            if (overlapX >= minOverlapX && overlapY >= minOverlapY) {
                return true;
            }
        }
        return false;
    }

    function recordPosition(window) {
        const g = window && window.frameGeometry;
        if (!g || g.width <= 0 || g.height <= 0) return;
        lastPosition = { x: g.x, y: g.y };
    }

    function restorePosition(window) {
        if (!lastPosition) return;
        const g = window && window.frameGeometry;
        if (!g || g.width <= 0 || g.height <= 0) return;
        if (!isVisibleOnScreens(lastPosition.x, lastPosition.y, g.width, g.height)) {
            return;
        }
        window.frameGeometry = {
            x: lastPosition.x,
            y: lastPosition.y,
            width: g.width,
            height: g.height,
        };
    }

    function trackPopup(window, shouldRestore) {
        if (shouldRestore) {
            restorePosition(window);
        }
        recordPosition(window);
        if (window.frameGeometryChanged && window.frameGeometryChanged.connect) {
            window.frameGeometryChanged.connect(() => {
                recordPosition(window);
            });
        }
        if (window.closed && window.closed.connect) {
            window.closed.connect(() => {
                recordPosition(window);
            });
        }
    }

    workspace.windowAdded.connect(window => {
        if (isPopup(window)) {
            trackPopup(window, true);
        }
    });

    const existing = workspace.windowList().find(isPopup);
    if (existing) {
        trackPopup(existing, false);
    }
})();
