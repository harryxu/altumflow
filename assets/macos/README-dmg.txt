How to install and open Altumflow on macOS

1. Drag Altumflow.app into the Applications folder.

2. Allow Altumflow on first launch
Official macOS builds use an ad-hoc signature and have no Apple notarization.
When you open Altumflow for the first time, macOS may warn that Apple cannot
verify the app for malware.

Click "Done" to close the warning without moving the app to Trash, then allow
the app in one of two ways:

Option A: System Settings
1. Open System Settings > Privacy & Security.
2. Scroll down to the Security section.
3. Click "Open Anyway" next to the notice for Altumflow.app and confirm.

Option B: Terminal
Run this command after copying Altumflow.app to Applications:

    xattr -dr com.apple.quarantine /Applications/Altumflow.app

Then open Altumflow from Applications.

3. Using Altumflow on macOS
- Altumflow runs in the top menu bar and hides its Dock icon while idle.
  Left-click the menu bar icon to open the translation window, or right-click
  it for Settings and Quit.
- To translate selected text from other apps with the global shortcut
  (Control+Option+T by default), grant Accessibility permission to Altumflow
  in System Settings > Privacy & Security > Accessibility when prompted.
- After you install a newer release, macOS may block launch or ask for
  Accessibility permission again because ad-hoc signatures change with each
  build.
