# Send to Machine and ZigZag Connect

**Proposal · 12 December 2026**

**Start with the current design.** Use the machine and hoop already selected in ZigZag. Keep the existing Send to Machine window, its machine dropdown, and the native Wi-Fi and USB discovery behavior. ZigZag Connect adds one way to send to the selected machine. Brother Skitch PP1 keeps its separate Bluetooth controls and playback experience.

**First milestone** — Send the same design to two sticks from one account. The first gets a PES file at the drive root. The second gets a JEF file in `EMB/Embf/`. One stick can be offline. Closing and reopening ZigZag preserves both assignments and both transfer results.

## Connect a stick in Studio

1. Choose your machine in the **Document** panel before pairing. Click the machine icon in the status bar, then **Use ZigZag Connect** beside **Instructions**. For a machine with Wi-Fi of its own, use **Settings → ZigZag Connect** instead.
2. Follow the Wi-Fi instructions on the stick. With the screen facing you and the USB plug pointing down, hold **BOOT**, the button on the left, for two seconds and let go. Enter the eight digits the stick shows and choose **Pair**. The stick is paired once: with no account it works on this network, and when you’re signed in ZigZag adds it to your account as well, to send from anywhere. A stick on firmware before 0.2.17 has no eight-digit pairing: sign in and enter the six characters it shows under **Add to ZigZag**.
3. A blue **Z** beside a machine means it has a paired stick, even when the stick is offline. ZigZag remembers the assignment on this computer. In **Settings → ZigZag Connect**, you can pair a stick, check its status and firmware, or change its machine.
4. While a newly paired stick comes online, **Connecting…** replaces the Send button for up to 20 seconds. If it still says **Offline**, check the stick’s Wi-Fi connection and refresh the list.
5. Check the machine and stick before choosing **Send**. Studio waits up to two minutes for the stick to confirm each file. If confirmation times out, check the stick before sending again. Sending a design does not start sewing.

In **File → Browse…**, choose **This Computer** or **Cloud Designs**. Click to select, Shift-click for a range, or Command-click (Ctrl-click on Windows or Linux) for individual designs. Choose **Send to Device…** in the footer or right-click the selection. Cloud sends use the saved cloud versions and leave your open tabs untouched. Double-click to open one design, or use **Open** or Return for the full selection.

A new local pairing can link to your account automatically once. Switching accounts leaves the existing link in place. To move it, choose **Link** beside the stick in **Settings → ZigZag Connect** while the stick is on your network. A stick has one account link. Linking it here replaces its previous link. For a stick paired in an older version, you may need to choose **Link** once.

## Device settings

A green dot beside the stick’s name means it’s online. In **Settings → ZigZag Connect**, use **Firmware** to check the installed version and **Machine** to change the assignment.

Choose **Files → Manage files…** to review the files on the stick. Select a file, then Shift-click another to select the range. Command-click (Ctrl-click on Windows or Linux) adds or removes individual files. Choose **Delete…** for the selection or **Delete All…** for the entire list. Review the filenames or count before confirming. Keep the machine idle until deletion finishes. This leaves your original designs on the computer intact.

On the stick’s local web page, firmware 0.2.10 adds **Display → Rotate display 180°**. The stick remembers the setting after a restart.

## Send several designs

Select designs in **Browse → This Computer** or **Browse → Cloud Designs** and choose **Send to Device…**. With Connect firmware 0.2.15 or later, ZigZag can group up to eight designs and 1 MiB of original file data into a single gzip download. The stick unpacks the designs before taking the drive offline and reconnects it once per group. Larger selections split into groups. Oversized files and older sticks use individual transfers.

A linked offline stick can queue several designs. Each queued design reserves its filename. Bring the stick online for EXP so ZigZag can check both the design and its INF thread colors before sending.

Each design gets its own receipt. If a transfer stops partway through, **Try Again** skips confirmed files.

## Transfer status and troubleshooting

A green **Sent** requires a completed job for the exact file and byte count. Until then, a queued job is still in progress.

- **Try Again** checks the stick for the original destination filename first. It stops if that name is taken. In a batch, confirmed files are skipped.
- **Check Again** checks an unconfirmed transfer without uploading. A missing receipt or matching filename alone cannot confirm delivery. If the upload response was lost, inspect the stick before starting another send.
- **Details → Copy diagnostics** includes the file name, size, elapsed time, firmware, stage, job ID when known, error code and retry counts. A generic device error does not identify which part of the write failed.
- **Settings → ZigZag Connect → History → View history…** lists up to 20 recent sends for the stick. Expand a job to copy its diagnostics. History is read-only. Retry from the original Send window while its design or Browse selection is still current.

The design row shows the output format. After a confirmed transfer, **Sent** returns to **Send** after three seconds. Errors and their details stay below the affected stick.

### Sending an edited design again

Studio remembers the destination and SHA-256 of a confirmed send for each stick, format and source file on this computer. Unsaved designs use the open tab. An existing name on its own never establishes ownership. Older deliveries without a local receipt keep their original files.

With a server and stick supporting conditional writes (Connect API 3), the stick checks the previous file under the USB storage lock. It stages the replacement before moving the original. If the bytes changed or there is too little room, the write stops. New files require an unused name. Earlier versions continue to use numbered names. A green **Ready** on the stick describes USB availability. Studio confirms delivery from the matching job receipt.

Studio retries temporary network failures twice when reading the file list or a receipt. It never automatically repeats an upload.

The following sections describe the broader roadmap, including offline queues and syncing machine assignments across computers.

## Recommended scope

| Decision | Recommendation |
| --- | --- |
| Where to manage connections | Use **Settings → Machines → [machine] → Connections** and the same connection menu in Send. A stick is one option on a machine. It can move to a different machine later. |
| Where the link lives | One account owns each active pairing. Every signed-in client sees the same sticks. Give the stick a separate, editable machine assignment. Support shared workshop accounts and permissions only if needed later. |
| How files travel | Start with the existing cloud inbox so the app and stick can use different networks. Keep the local setup page available. |
| First release | Desktop setup, multiple sticks, single-file exports, visible queues and recovery. Start hardware testing with PES and JEF. Allow other supported single-file writers and custom machines through the test flow. |
| What counts as success | The stick confirms the write. The person verifies that the machine can open the design. |

ZigZag already has account verification, synced machines, stitch planning and file writers. The server and stick already handle pairing, delivery and receipts. The main missing pieces are **syncing assignments, a destination picker that works for file-only machines, and reliable status across clients**.

## What the person sees

### Brother Skitch PP1

When the document uses a PP1, **Send to Skitch** opens the existing Skitch window. On Bluetooth-enabled builds, opening it starts scanning if a connection is needed. Keep trial, playback, color changes, pause and progress there. An active PP1 job continues to use its session controls. Omit PP1 from the file destination list and stick setup.

### Send to Machine

Open **File → Send to Machine**. Keep the existing design thumbnail, dimensions, stitch count, colors and machine dropdown. If no machine is selected, use that dropdown. Keep automatic discovery for supported connections while the window is open. Saving a profile starts no background polling.

| Situation | What appears in the existing list |
| --- | --- |
| No direct USB connection found | Keep **Not found**, **Instructions**, and **Refresh**. Place a blue **Use ZigZag Connect** link immediately after Instructions. |
| Machine with Wi-Fi of its own | Leave out **Use ZigZag Connect**, found or not. A stick already paired with it still appears. |
| Compatible Wi-Fi machine or USB cable found | Keep the existing destination and **Send** controls. No account or additional setup is required. |
| Stick paired with the selected machine | Show a stick icon, the machine name, **ZigZag Connect** with the stick label, and **Send**. Suppress the redundant **Not found** row. |
| Multiple matching sticks | Show one destination per stick. Give each its own Send action and transfer result. Keep other machines’ sticks out of the list. |

### First use

**Use ZigZag Connect** opens a brief introduction on the first visit. Show the device with a sample design on its screen alongside **Send designs over Wi-Fi**.

> ZigZag Connect is a Wi-Fi USB stick that stays plugged into your embroidery machine. Designs you send from ZigZag appear in the machine’s USB menu.

**What is ZigZag Connect?** in Settings and both **Learn more about ZigZag Connect** links in Send to Machine open the [ZigZag Connect landing page](https://zigzag.diy/connect-usb/) without starting setup. Record the introduction as seen locally only after **Set up ZigZag Connect**. Closing or cancelling the introduction leaves it available. Later visits start setup directly.

### Set up a ZigZag Connect stick

Keep the Back icon and centered progress indicator. With a selected machine, users see **Wi-Fi → Pair device**, signed in or not. Signing in is offered, never required: a stick works on its own network without an account.

1. **Wi-Fi.** Show a small outline of the stick beside “Scan the QR code on the stick with your phone and choose your 2.4 GHz Wi-Fi network.” Use **Setup help** for plugging it in, joining ZigZag-Setup and reopening the phone setup page. The QR code sets up Wi-Fi only. The Wi-Fi password stays in that setup flow. If the stick is already on Wi-Fi, continue directly to pairing. Reserve firmware installation and first-boot confirmation for help with an unprepared board.
2. **Sign in**, only when the user chooses to or the stick is on firmware before 0.2.17. Show **Sign in or create an account**, then “We’ll email you a sign-in code.” Use `hello@example.com` as the placeholder for the empty email field. Email a six-digit sign-in code and show a centered field with **Verify email**. The first verification creates the account. Email verification never pairs a device.
3. **Pair device.** Say which button and where: with the screen facing the user and the USB plug pointing down, hold **BOOT**, on the left, for two seconds and let go (RESET is across from it, and holding BOOT for five seconds clears the stick). Then enter the **eight digits it shows**. Accept paste and spaces. The code never leaves the computer. The stick is paired once: signed in, ZigZag hands it a link to the account’s relay inside the paired session, so there is no second code. Say so on the page. Distinguish the digits from the email code. For a wrong or expired code, ask for the one showing now. A stick that’s found with no code to pair with (it ran out, or was used on the stick’s own page) is told apart from one that announces itself but can’t be reached, and from none at all. For those two, offer **Manual Address**, a link that opens a field over the code, for the address under the code on the stick’s screen. When nothing answered, a Mac also gets **Local Network Permission**, which opens System Settings. For too many attempts, ask the user to wait a minute. The Mac App Store and Microsoft Store builds are made without `connect-direct` and have no encryption of their own. They take the same eight digits: ZigZag unlocks the stick with them over the local network (in the clear, as the stick’s own page does), the stick fetches an account code from the server, and ZigZag passes it on (`connect/nearby.rs`, firmware 0.2.23 or later). Those builds need an account, and send through it. Only a stick on older firmware shows a **six-character code** itself, under **Add to ZigZag**; it is still accepted.
4. **Return to the machine.** Wait for the stick to confirm the link. Associate it with the machine selected at the start of setup and preserve its hoop. Return to the same window. There is no device naming, second machine choice or hoop prompt. If that machine has been removed, ask for a replacement. Let users change the assignment later without re-pairing.
5. Offer a test transfer when needed. Confirm that the machine can open the file from its USB menu before marking compatibility as verified.

### Send a design

Use the selected profile’s file format and the design’s current hoop. Check the destination when the user chooses **Send**. If a stick is offline, offer **Queue** on its row and wait for confirmation. Show upload, queued, saved or failed states with that destination. A paired stick has an account association, which alone does not establish current reachability.

Identify each physical machine and stick independently of model names. Never fall back to a different destination automatically. A queued file stays with its chosen device even if the user changes machines.

With the window closed, the status bar should show **1 pending** or **2 transfers**. Clicking opens the relevant transfers, including the machine, connection, device name, design, timestamp, result and available action. Keep errors visible until reviewed.

If the target differs from the editor’s machine, offer **Prepare for [machine]**. Replan a temporary copy with the target’s stitch rules and a compatible hoop, show any differences, then require confirmation. Leave the original design, other tabs and default machine alone. Block an empty or oversized design and offer to return to the editor. Never silently scale it.

### Manage and move a stick

Open the menu beside the stick label or visit **Settings → Machines → [machine] → Connections**. Each paired device has **Rename**, **Change machine**, **Test**, **Transfers**, **Files** and **Unlink**. A machine can have several sticks. A stick has one active assignment. Changing it preserves the account link and files already on the stick.

Before changing machines, show outstanding sends. Offer **Cancel waiting sends** with confirmation, or wait for them to finish. Once a download starts, wait for a terminal result. Enforce this on the server too. A second computer with an old selection must review the new machine before sending. For a physically moved stick, change the assignment before powering it on at the new machine. Queued work can start as soon as it reconnects.

Signing out hides the account’s devices on this client. Unlinking revokes the link and clears server-side work. Warn that a download already in progress may finish and previously written files remain on the stick. Give separate instructions for clearing files and Wi-Fi before gifting it. After a reset, reconcile by the ID returned from pairing and review the previous assignment and pending work before releasing old jobs.

## What “connected” and “sent” mean

Keep discovery scoped to the open Send window. Stop discovery when it closes. During pairing, explicit checks and transfers, distinguish the account link, stick reachability, USB connection and transfer result. Hide stale status when the operation ends. A stick powered by a charger can be online. A computer can also appear as a USB host.

| Evidence | App wording and behavior |
| --- | --- |
| Code claimed, awaiting first authenticated poll for this link | **Waiting for device**. Prior check-ins from a reset stick do not count. |
| Server reports `online` | **Online**. The stick checked in within 60 seconds. Otherwise show **Offline** with last seen. If the app cannot reach the server, show **Status unavailable** and timestamp the cached data. |
| Fresh `machineConnected` is true, false or null | **USB connected**, **No USB host** or **USB unknown**. When offline, suppress stale green indicators. The model comes from the person’s choice. |
| Preparing locally, then posting bytes | **Preparing** → **Uploading**. Send the machine files and delivery metadata. Keep the editable design local. |
| Server returns 202 with a job ID | **Queued** or **Waiting for [stick]**. The app can close. If the app is offline before upload, offer Retry or Export. A lost response after upload needs reconciliation. |
| Device has requested the file | **Delivery started**. Requires exposing the server’s existing `fetched` flag. This can include retries. Disable Cancel. |
| Device acknowledges a successful write | **Saved to [stick]** and the path. Allow a moment for the drive to reappear, then open the machine’s USB menu. If necessary, leave and reopen that menu. |
| Failed, expired, cancelled or uncertain | Give a specific next step. Free space, correct the path, review and resend after expiry, or check history before retrying an uncertain upload. |

The current stick cannot confirm a machine imported the design, started sewing or finished stitching. Even the write receipt can arrive before the stick hands the drive back. Reserve **USB ready** for future firmware that reports that handoff. Keep live stitch progress in integrations that actually observe it.

## Machine compatibility and file preparation

**Eligibility question** — Can this machine open an embroidery design from an ordinary USB flash drive? A computer-only port cannot do this. The current stick presents FAT16 storage. Power, filesystem, directory rules, supported file versions and how the machine notices a refreshed drive all affect compatibility. [Brother distinguishes media and computer ports](https://support.brother.com/g/b/sp/faqend.aspx?c=gb&faqid=faqh00100271_001&lang=en&prod=hf_1000e_euk). [Brother’s XP1/XP3 guidance specifies FAT32](https://support.brother.com/g/b/faqend.aspx?c=eu_ot&faqid=faqh00101388_000&lang=en&prod=hf_inovxp3euk), so flag those for investigation before claiming support.

Use the existing machine profile for format, hoop, minimum stitch length and locks. Add optional USB import rules keyed by model, inherited by custom copies with overrides. Include relative folder, filename restrictions, format/version, companion requirements, known limits and a short instruction for finding the file. Track Connect testing separately from the existing profile’s sewing-test flag.

| Profile or use case | Proposed output | Important detail |
| --- | --- | --- |
| Brother PE800 | `Poppy.pes` | Test drive recognition and PES version on hardware. |
| Janome MC550E | `EMB/Embf/Poppy.jef` | [Janome also permits the drive root](https://www.janome.com/wp-content/uploads/2024/10/formatting-your-usb-stick-for-first-time-use-550e.pdf). |
| Confirmed VP3 or DST reader | `Poppy.vp3` or `Poppy.dst` | Use the specific model’s directory and limits. Keep thread order visible for DST. |
| BERNINA profile requiring colors | `Poppy.exp` and `Poppy.inf` | Treat both as one design. Enable after testing grouped delivery. |
| Unlisted machine | User chooses a supported file type, hoop and folder | Offer a test, save working settings, and mark as user-configured. Never guess PES or send Bluetooth PEN. |

Generate bytes locally with the existing export writers. Validate format limits, stitch bounds, available space and all paths. The current limits are 8 MiB per file, 95 UTF-8 bytes per relative path and three folders. Allow the firmware’s extra 16 KiB space check. Show the exact filename, sanitize it for the model and preserve extensions. Treat cached free space as an estimate.

**Protect existing designs.** Current firmware can replace a file at the same path. Use unique, readable names for the pilot. For general release, add device-side collision protection under exclusive drive access. On collision return a distinct error and suggest a new name. Make retries of the same job safe after a lost receipt. A cached directory listing alone misses files saved by the machine.

## Implementation sequence

Baseline reviewed in ZigZag `main` at `87de71d`, zigzag-server `8ad0baf` and zigzag-connect `6692d7a` (0.2.0 pre-release). ZigZag’s current review checkout predates the shared Send window. The server code has Connect routes on main. Production deployment and hardware compatibility remain to be verified.

### 1. Prove the complete path on a bench

- Verify migrations 0026–0028, the Connect binding, file storage and account routes on a test server. Point a development build at it with `ZIGZAG_SERVER` and use matching test firmware. Respect the app’s existing official-build and custom-server rules.
- Use the existing email flow, `POST /v1/connect/link`, `GET /v1/connect/devices`, `POST /v1/connect/devices/{id}/files?path=…` with raw bytes and `GET /v1/connect/devices/{id}` for jobs. The stick polls its inbox, downloads the file and acknowledges it. The app uses the account session. Only the stick receives its device token.
- Pass when one actual machine can open a test file, then see a second design without a power cycle. Record manual refresh steps if required. Test the hardware early while UI work proceeds.

### 2. Save assignments and make sends safe across clients

- In `zigzag-server/src/connect.ts`, extend the existing device view and name-only PATCH with an optional assignment. Store it with its revision in the per-device `ConnectDevice` object so assignment changes and queue admission can be serialized. Keep ownership in `connect_devices`. Clear assignment state on unlink and account deletion.
- Store the synced profile ID, display name, effective USB rules and a fingerprint of the export settings. On missing, edited or replaced custom profiles, prompt to review or reselect after settings sync. Never resolve a device by display name. Keep `Profile.link` available for existing native connections.
- Require the expected assignment revision on assigned-device sends and edits. Reject stale requests and reassignment during outstanding sends. Freeze destination, revision, path and bytes when queued. Deduplicate retries with a client request ID scoped to the device and payload. Return the original job after a lost response. Expose cancellation eligibility and a check-in for the current pairing. Preserve the device wire protocol for single files.
- The server can reuse a device ID after a same-account reset. Pause prior job offers during relinking, clear stale presence, then require review before resuming. Never inherit work across accounts. Use the existing owner check on every operation and keep codes, tokens and design contents out of logs.
- Keep the current limits visible when relevant. Each account supports 10 sticks, each stick queues 10 sends for up to seven days and retains 20 completed jobs. Remove uploaded bytes on completion, cancellation, expiry or unlink. Explain temporary cloud storage before the first send.

### 3. Build desktop setup, sending and recovery

- Add `src/cloud/connect.rs` using the shared authenticated client and transport. Reuse `src/studio/account.rs`, machine settings and `src/editor/machines.rs`. Keep network work off the UI thread, reuse the session, renew on expiry and discard stale responses after account changes.
- Extend `src/studio/machines.rs` and `src/studio/wlan.rs` to group connections under machines. Use the existing Wi-Fi discovery, USB send and Bluetooth controls. Scope account checks to the Connect option. Remove the native-link requirement for picking a Connect profile. Extract shared preparation from USB export using `write_format_with` and `companions` in `src/formats/mod.rs`. Avoid the Brother Wi-Fi PES fallback and its brand-specific USB checks.
- Reuse the app’s discovery and mount checks while Send is open. Check the destination again before writing. Never use a saved profile or a previously seen IP address alone as proof of identity. Stop USB and Wi-Fi discovery on close. Keep Bluetooth session updates active only for the lifetime of that session.
- Fetch paired stick assignments on sign-in or opening Send. Avoid periodic checks for idle sticks. During pairing or an active transfer, poll only the relevant device every 2–3 seconds. Back off for queued or unreachable devices and stop at a terminal result or sign-out. Restore transfers by account, device and job ID. A missing job is unconfirmed until reconciled. Cancel through `DELETE …/jobs/{job}` only before first fetch. Refresh on a cancellation race.
- Let users list and delete files with confirmation while online. Explain that **Rescan** briefly removes the drive from the machine. Never rescan automatically. Offer firmware updates separately with restart guidance.

### 4. Broaden compatibility and ship

- For multi-file designs, negotiate a grouped job with newer firmware. Stage and verify all parts while the drive is hidden, publish together with recovery after interruption, then acknowledge once. Keep normal Export available on older devices. Add explicit drive-ready reporting if needed. Never simulate a device progress percentage.
- Start with desktop, then expose the same preparation and transfer behavior through the shared iPad/Android bridge and the web editor. Verify each client’s account and custom-profile sync, browser request permissions and background resume. Direct LAN sending and in-app Wi-Fi provisioning can follow independently.
- Publish a per-model matrix with **Tested**, **User reported**, **Untested** and **Incompatible**. Record machine and stick firmware, power stability, cold insertion, refresh, actual file open, hoop, colors and machine-written file preservation. Use the existing firmware release checklist before public rollout.

## Acceptance tests

| Exercise | Pass condition |
| --- | --- |
| New account, existing account, expired code, reset, interrupted setup | Pairing resumes with the right account. A second signed-in client sees the same assignment. Guests and unrelated accounts cannot access it. |
| Two sticks of the same model, two different models, concurrent sends | Each receives only its selected design in the exact expected format and path. Results remain distinct after a restart. |
| Offline queue, lost response, repeated click, cancellation race, full drive | No false success, duplicate file or silent replacement. A retry has an explicit outcome. |
| Change machine from a second client, remove a custom profile, move a stick | Stale sends are refused. Old work is resolved before reassignment. The next send uses the new profile without re-pairing. |
| Machine reading or saving during delivery, power loss, partial companion transfer | Existing files survive. No incomplete design is advertised as ready. A failed attempt has a recovery path. |
| Switch a PE900 from Wi-Fi to a stick and back | The machine appears once. Only the selected method receives each file. Direct send still works when signed out. |
| First use | Learn more opens the landing page. Cancel preserves the introduction. Starting setup suppresses it next time. Successful pairing retains the selected machine and hoop. |
| QR setup, email verification and device code | The phone handles network credentials. Pairing needs no account. The stick’s eight digits pair it once, and a signed-in ZigZag links it to the account itself. Six-character codes are only for sticks on older firmware. |
| Direct discovery | Opening Send discovers the selected profile’s supported direct connections. Instructions, Refresh and the existing machine dropdown remain functional. |
| PP1 session | Send on a Skitch document opens Bluetooth controls directly. A running job stays in that experience. The file picker and stick setup never offer the PP1 as a file destination. |
| Idle behavior | Saving a profile starts no polling. Closing Send stops discovery. Only an active PP1 session or pending job continues to receive updates. |
| Regression checks | Skitch, direct Wi-Fi, cable, manual export and signed-out editing continue working. |

Automate the account and job cases in `zigzag-server/test/connect.test.ts`, use a fake cloud transport for Rust and Send window tests, and reserve physical recognition and refresh claims for real machines.
