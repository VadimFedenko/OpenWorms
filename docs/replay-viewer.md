# ReplayViewer

[Open the web viewer](https://vadimfedenko.github.io/OpenWorms/) and drop a `.WAgame` file onto the player or click **Open** beside **PLAY**. The web and Windows viewers load `User/Games/demo.WAgame` automatically. Passing a replay to `openworms.exe` opens that file directly. Click the spinner to cancel loading a replay.

## Connect your game folder

Choose **Continue with Minimal** to start without artwork. For **Legacy**, drop your W:A folder or its `Data` subfolder onto the startup dialog. Some browsers also offer **Choose game folder**. Use the full installation for custom voices or if an older recording asks for a map by name.

The viewer remembers Minimal or Legacy in this browser profile. It reopens the folder when permitted and caches only the game files it reads in IndexedDB. If permission expires, the viewer can still use cached files. For missing maps, artwork or voices, or to change installations, open settings and select **Choose game folder**. Clearing site data removes the cache and preferences.

The viewer saves display settings, playback speed, chat and inventory preferences, controls, language, volume and mute state locally. Imported graphics packs are saved unless they contain executable code. Sound starts at 30% by default. If the browser blocks playback, click or press a key to start audio.

## Find a turn

- Hover over a coloured segment to see the player, turn number and time. The skip buttons move between turn starts.
- Skulls mark losses on other teams. Self-kills count losses on the active team, including drownings. Hover for totals or click the marker row to jump to the beginning of that turn.
- Drag the white handle to scrub. The duration is an estimate while the file is being scanned. Drag all the way right to request the actual end. Click the speed to cycle playback rates.

## Camera and display

Click the game area to capture the mouse. Move the mouse to scroll the camera. The player controls are covered while the mouse is captured. Press **Esc** (the default `unlock_pointer` shortcut) to unlock the mouse and use the timeline or player controls. The browser also supports its own Escape gesture for exiting mouse capture. This works in the Windows and browser viewers, including while paused. Hold the left or middle mouse button in a replay (middle button in local play) to override automatic camera following. Shift and the middle button accelerate movement.

In the browser, **Settings → Display** lets you scale the HUD separately from camera zoom. The viewer shrinks it to leave room for the inventory and restores your preference when space permits. Try 75% or 50% resolution on slower devices. The frame is limited to 4096 pixels per side and 3840 × 2160 pixels in total. Resolution, HUD size and scenery detail stay in this browser.

See [display shortcuts](../User/README.md#match-display) for labels, clocks and terrain detail.

## Take over a replay

Wait for seeking to finish, then click **PLAY** during a live turn, even while paused. If the round has ended, rewind into it. You can continue a recording that cuts off mid-round. You control each team in turn on the same device. The timer, physics and weapon charges keep running between inputs.

On touchscreens use the on-screen controls. The table lists the [Windows defaults](../apps/desktop/defaults/controls.cfg).

| Action | Controls |
| --- | --- |
| Move and aim | Arrow keys. Hold Shift to keep facing the same way. |
| Jump | Enter jumps forward, Backspace jumps up. Double-tap for alternate jumps. |
| Choose a weapon | Right-click for inventory and left-click to select. F1–F12 select weapon groups. Press the same key again to cycle weapons. The grave key selects utilities. |
| Adjust a weapon | Number keys set fuse or herd size. Minus and plus set bounce. Left and Right set strike direction or rotate a girder. |
| Fire | Press Space or hold and release for power. Left-click the map for targeted weapons. |
| Use a weapon while roping | Enter uses the weapon. Space detaches. |
| Help and full screen | F1 and F11 during replay. Ctrl+H and Alt+Enter during local play. |

Ctrl+right-click pins or unpins the inventory across actions and turns. Right-click still toggles selection. While the mouse is captured, the inventory has its own visible cursor.

Clicking **Replay** discards your local turns and returns to the recording paused where you took over. Closing the viewer or opening a new file also discards those turns. The recording itself stays unchanged.

The player toolbar provides playback controls and volume in both replay and local play. Switching away releases the mouse and temporarily pauses both replay and local play. Returning to the window resumes playback unless you had paused it yourself. When a local round ends, the recording resumes where you took over, provided there are frames left to play.

## Replay chat

Page Down opens the chat and Page Up hides it. Ctrl+Up and Ctrl+Down adjust its fixed height one row at a time. You can also drag the lower edge. Ctrl+Page Down pins the chat open. Ctrl+Page Up releases it.

With chat open, press Enter during replay or type `/` during local play to start a slash command. Type `ex name` or `ignore name` to hide public messages from a player, and `inc name` or `unignore name` to restore them. Omit the name to change everyone. Enter applies the command. Escape unlocks captured mouse input, and Escape with the mouse unlocked cancels the command. Ctrl+F1 through Ctrl+F7 toggle individual players. These filters survive seeking within the same recording.

Anonymous messages appear in yellow brackets. Alliance messages use the alliance colour. When the recorded local player is outside the alliance, only `*Whisper*` appears. Replay viewing does not send messages or activate away mode.

## Playback warnings

If a checksum differs, the viewer keeps playing and reports the first warning and the total count. On Windows, open **Replay details** from the gear to inspect the warning and game version. The sync counter counts matching periodic checks. The opening checksum has its own status.

[Settings and custom controls](../User/README.md#language-and-controls) · [File limits and CLI diagnostics](development.md#replay-limits-and-diagnostics)
