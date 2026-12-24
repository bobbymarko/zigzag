# ZigZag for the Mac App Store

The [Mac App Store workflow](../../.github/workflows/mac-app-store.yml) builds
the same `zigzag-studio` desktop editor as the [direct Mac download](../../RELEASE.md#mac).
It opens in the full layout with Mac menus, desktop shortcuts, panels and
the stitch renderer choice. It uses the desktop Rust sources and builds
for both Apple silicon and Intel.

| Distribution | Contents | Updates |
| --- | --- | --- |
| GitHub DMG | Desktop editor, CLI, MCP helper and agent support | ZigZag updater |
| Mac App Store | Sandboxed desktop editor, with external agents disabled | App Store |

The two distributions share the bundle ID and app name. Treat them as
alternative installations. Use a separate test account or Mac to compare
them. The sandbox has its own settings and recent files. To reopen an
existing project, use File › Open or choose a folder in Browse. The app
keeps security-scoped bookmarks with its local session, recent files and
Browse history.

## Check without credentials

On a Mac with Xcode, Python 3 and Rust installed, run

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
bash packaging/macos/make-app.sh --app-store --universal
python3 packaging/macos/check-store.py
dist/mac-app-store/ZigZag.app/Contents/MacOS/zigzag-studio --self-check
```

The ad hoc build is for local testing. It stays in `dist/mac-app-store/`.
The normal `--release` command still produces the Developer ID DMG.
The workflow sets `ZIGZAG_OFFICIAL_BUILD=1` to include ZigZag's online
services. Local builds leave those services off by default.

## Set up Apple distribution

1. Use the [existing macOS version of ZigZag Embroidery](https://appstoreconnect.apple.com/apps/6841150393/distribution/macos/version/inflight)
   under `dev.zigzag.studio`. Use the desktop build and Mac screenshots for
   this platform. Leave the iPad version's Apple silicon Mac option off.
2. Create a Mac App Store distribution provisioning profile for that
   explicit App ID. Include the Apple Distribution or Mac App Distribution
   certificate that will sign ZigZag. Obtain a Mac Installer Distribution
   certificate for the package. Export both identities with their private
   keys to one password-protected PKCS#12 file.
3. The Account Holder first needs to [request API access](https://developer.apple.com/help/app-store-connect/get-started/app-store-connect-api/).
   Create a dedicated App Store Connect team API key with access to
   [upload builds](https://developer.apple.com/help/app-store-connect/manage-builds/upload-builds/).
   Review the key's team-wide access and keep the private key secure.
4. Create a GitHub environment called `mac-app-store`. Restrict it to
   protected `v*` release tags and require review of deployments. Protect
   tag creation and changes to the workflow and packaging scripts.
   Set the following in the environment. Use `base64 -i FILE` on macOS
   for the three encoded files and keep them out of Git and logs.

| Kind | Name | Value |
| --- | --- | --- |
| Variable | `MAC_STORE_TEAM_ID` | Apple Developer team ID |
| Variable | `ASC_KEY_ID` | App Store Connect API key ID |
| Variable | `ASC_ISSUER_ID` | Team API issuer ID |
| Secret | `MAC_STORE_CERTS_P12_BASE64` | Encoded encrypted PKCS#12 file |
| Secret | `MAC_STORE_CERTS_PASSWORD` | PKCS#12 export password |
| Secret | `MAC_STORE_PROFILE_BASE64` | Encoded Mac distribution profile |
| Secret | `ASC_PRIVATE_KEY_BASE64` | Encoded App Store Connect `.p8` file |

## Release and review

Merge the workflow to `main` before tagging. In Actions, run **Mac App
Store** with **Upload** unchecked for a credentials-free build first.
When ready, set the **repository variable** `MAC_APP_STORE_ENABLED` to
`true`. A published stable `vX.Y.Z` release then starts the workflow.
For an existing release containing this workflow, select its tag and
check **Upload**. The tag must match Cargo's version and belong to the
history of `main`. Each build uses the workflow run number and attempt
as its `CFBundleVersion`. Re-run all jobs for a fresh build number.

After a stable release, open the **Mac App Store** run in GitHub Actions.
Review the tag and commit before approving the `mac-app-store` deployment.
A separate runner verifies the archive, signs the app and package,
validates the package with Apple and uploads it to App Store Connect.
Check processing before retrying a timed-out upload. Review submission and
public release stay manual. Check any existing automatic TestFlight groups
before the first upload. Set the repository variable to `false` to stop
future uploads. A Store failure leaves the GitHub downloads available.

After Apple finishes processing, open the macOS version in App Store Connect.
Choose the build from this run under **Build** and save the version. If a
preview build is already selected, replace it with the release build.
The Store bundle declares no non-exempt encryption. Recheck this if a
change adds encryption beyond the services supplied by macOS. Sending
straight to a ZigZag Connect (the `connect-direct` feature) is encryption
of ZigZag's own, so the Store build is made without it. It takes the
same eight digits from a stick, but only to add the stick to the account:
plain HTTP on the local network, nothing sealed (`connect/nearby.rs`).
Its `zigzag-ecp` has no cryptography crates in it (the `sealed` feature is
off): check with `cargo tree` if that crate changes.

### The incoming connections entitlement

`com.apple.security.network.server` is needed, although ZigZag is no web
server: the sandbox refuses every `bind` without it, and that includes
listening for UDP replies. Apple's automated check can't see this and may
ask. Keep this in **App Review Information › Notes**, and send the same as
a reply if the question comes up:

> ZigZag sends designs to embroidery machines on the local network, and
> needs com.apple.security.network.server to receive their replies.
>
> 1. Necchi Logica NCH05AX machines (MyPatterns protocol). ZigZag broadcasts a
>    UDP discovery message, and machines reply to UDP port 8889 on the Mac.
>    ZigZag binds that port to receive the discovery, status and transfer
>    replies. To see it: choose the Necchi Logica NCH05AX as the machine,
>    open Send to Machine and click Wi-Fi (experimental).
> 2. ZigZag Connect, a Wi-Fi USB stick that plugs into an embroidery
>    machine. ZigZag binds a UDP socket to receive the sticks' mDNS replies
>    when it looks for them on the network.
> 3. Opening files in the window that's already open. ZigZag listens on a
>    TCP port on 127.0.0.1 only, so a second launch can hand its files to
>    the running app. This can be seen without any hardware: with ZigZag
>    open, run `lsof -nP -iTCP -sTCP:LISTEN | grep -i zigzag`.
>
> Without this entitlement the sandbox refuses to bind these sockets and
> machines can't be found. ZigZag accepts no connections from the internet.

Before submitting, test an Apple-signed build on a clean Mac. Open, save,
overwrite, export and reopen files after restarting. Test a removable
drive, Browse, recent files, fonts, the palette picker, stitch preview,
sharing, and Bluetooth and local network machine transfers. Confirm that
the updater and external agent controls are absent. Check Settings ›
Account › Delete Account using a disposable test account. Deletion removes
cloud designs and credits across devices. Review the privacy
manifest, account features, data disclosures, export compliance, age
rating and review notes against the shipping build.
