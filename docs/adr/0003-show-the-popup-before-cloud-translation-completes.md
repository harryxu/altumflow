# Show the popup before cloud translation completes

The translation popup shows the source text and a loading state as soon as it opens. The cloud request runs asynchronously so provider latency does not delay the popup's first frame.

Measure the warm shortcut-to-first-frame latency and idle resident memory on Omarchy and KDE Plasma as part of the GPUI evaluation. The initial goals are a 95th-percentile latency of at most 150 ms and an idle RSS of at most 100 MiB. Measure cloud response time separately.

Start with a native Rust and GPUI prototype. Verify desktop shortcut activation, selection capture, first-frame rendering, dragging, and resizing on both target desktops. Use a stub translation backend to test the local path before integrating the cloud APIs. Choose the UI framework after measuring this prototype. If GPUI misses the required window behavior or performance, evaluate Slint with the same workflow.

## Desktop acceptance

On each target desktop, test selection in a browser, a terminal, GTK and Qt text controls, and at least one XWayland application. Record which cases support one-key translation and verify the manual copy-and-paste path. On a dual-monitor setup, verify that the popup reopens centered on the current screen, can be moved and resized, and retains its last size. Use delayed stub responses to verify that an earlier request cannot overwrite the current result.
