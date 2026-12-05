# Prio (Android)

Flutter app for Prio. Data is stored locally and can sync with a Prio server.

## Sync

Open Settings in the app to join or sync. The server URL defaults to
`https://prio.rooday.com/sync`.

## Release build

From `apps/mobile`:

```
flutter build apk --release --split-per-abi
```

APKs land in `build/app/outputs/flutter-apk/` (`app-arm64-v8a-release.apk` for
most phones, `app-x86_64-release.apk` for the emulator).

### Signing

Create a keystore once (keep the passwords in a password manager):

```
keytool -genkeypair -v -keystore %USERPROFILE%\.prio\release.jks -alias prio -keyalg RSA -keysize 4096 -validity 10000
```

Then create `android/key.properties` (git-ignored; so is `*.jks`). On Windows
double the backslashes (or use forward slashes):

```
storeFile=C:\\Users\\<you>\\.prio\\release.jks
storePassword=...
keyAlias=prio
keyPassword=...
```

Use an absolute `storeFile` path; a relative path is relative to `android/`.
If `key.properties` exists, the release build is signed with it and fails if a
field is missing or the keystore file is not found. If it does not exist, the
release APK is signed with the debug key (Gradle prints a warning), so CI
builds still work. Do not distribute debug-signed APKs.

### Install

```
adb install -r build/app/outputs/flutter-apk/app-arm64-v8a-release.apk
```

### Each release

Bump `version` in `pubspec.yaml` (for example `0.3.0+1` to `0.3.1+2`; the number
after `+` is the Android versionCode and must increase).

### Back up the keystore

Store `release.jks` and its passwords in a password manager. If you lose it,
updates signed with a new key cannot install over the existing app. You would
have to uninstall first, which deletes local data. Synced data comes back by
joining again.

## Dev tooling

- `tool/e2e.sh`: end-to-end run against a local server and the emulator
  (for example `bash tool/e2e.sh smoke`).
- `tool/codegen.sh`: regenerates generated code.
