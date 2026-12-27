# Google Play Store Release Checklist — Reminisce

## Build & Package Details

- **Application ID:** `org.openreminisce.app`
- **Version:** `1.12` (`versionCode 13`)
- **SDK targets:** `minSdk 26` (Android 8.0) / `targetSdk 36` (Android 16) / `compileSdk 36`
- **Signed AAB output:** `android_app/app/build/outputs/bundle/release/app-release.aab`
- **Build command:**
  ```bash
  cd android_app
  ./gradlew testDebugUnitTest lintRelease bundleRelease
  ```
- **Note:** Keep `android_app/keystore.properties` and your `.jks` upload keystore backed up securely offline (and opt into Google Play App Signing).

## Required Public URLs (`www.openreminisce.org`)

- **Website / Marketing URL:** `https://www.openreminisce.org/`
- **Privacy Policy URL:** `https://www.openreminisce.org/privacy`
- **Account & Data Deletion URL:** `https://www.openreminisce.org/account-deletion`
- **Support / Developer Email:** `lubo.drobny@gmail.com`

## Play Console Policy Declarations

### 1. Data Safety
- Does the app collect or share user data with the developer or third parties? **No** (100% self-hosted; no developer servers, no analytics, no ads).
- Note in optional description that photos, videos, EXIF/GPS metadata, and login tokens are sent strictly to the user's own self-hosted Reminisce server over HTTPS.
- Data encrypted in transit? **Yes** (HTTPS enforced by default; TOFU SHA-256 pinning for private LAN/Tailscale).
- Account deletion URL: `https://www.openreminisce.org/account-deletion`.

### 2. Photo and Video Permissions (`READ_MEDIA_IMAGES` / `READ_MEDIA_VIDEO`)
- Declare as **core app functionality**: automatic background backup of the user's full photo and video library to their self-hosted Reminisce server, plus local gallery browsing and upload-status badges.
- Record and attach a short screen-capture video showing:
  1. Logging in to a Reminisce server (or scanning QR).
  2. Granting Photos & Videos permission.
  3. Triggering Quick/Full Upload and seeing photos appear in the Server Gallery tab.

### 3. Foreground Service (`FOREGROUND_SERVICE_DATA_SYNC`)
- Declare as **user-initiated / background media backup sync** with a persistent progress notification (`BackupWorker` via WorkManager).
- Include the same or short demo video showing the ongoing upload notification.

### 4. App Access (Reviewer Credentials)
- Because `LoginActivity` requires a server URL and account, Google Play reviewers **must** be able to sign in.
- Provide a dedicated temporary HTTPS **reviewer demo server URL + username/password** (with a few sample non-sensitive photos) in **Play Console → App content → App access**. Keep the demo server online throughout review.

## Store Listing Graphics & Testing

- **App icon:** [play-store-assets/icon-512.png](play-store-assets/icon-512.png) (`512 × 512` PNG, generated from `play-store-assets/icon-512.svg`).
- **Feature graphic:** [play-store-assets/feature-graphic-1024x500.png](play-store-assets/feature-graphic-1024x500.png) (`1024 × 500` opaque PNG, generated from `play-store-assets/feature-graphic-1024x500.svg`).
- **Phone screenshots:** at least 2 screenshots (recommended: Login/QR pairing, Local Gallery with upload badges, Server Gallery with AI search, Photo Detail/Map view).
- **Closed Testing (personal Play developer accounts):** 12+ opted-in testers continuously for 14 days before applying for production access. (Organization accounts with a D-U-N-S number skip this requirement.)
