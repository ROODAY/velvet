import { Alert, Link, Typography } from "@mui/material";
import { olderSide } from "../lib/versions";

export const SOURCE_URL = "https://github.com/porplehq/velvet";
/** Porple LLC, who makes Velvet. */
export const PORPLE_URL = "https://porple.software";

function Row({ label, value }: { label: string; value: string }) {
  return (
    <Typography variant="body2" sx={{ display: "flex", gap: 1 }}>
      <Typography component="span" variant="body2" color="text.secondary" sx={{ minWidth: "5em" }}>
        {label}
      </Typography>
      <Typography component="span" variant="body2">
        {value}
      </Typography>
    </Typography>
  );
}

/** `serverVersion`: the signed-in server's version; null (no Server row) when signed out or not known yet. */
export function AboutLinks({ serverVersion }: { serverVersion: string | null }) {
  const older = serverVersion === null ? null : olderSide(__VELVET_VERSION__, serverVersion);
  return (
    <>
      <Typography variant="body2">
        Velvet Tasks ·{" "}
        <Link href={PORPLE_URL} target="_blank" rel="noopener noreferrer">
          A Porple Product
        </Link>
      </Typography>
      <Row label="Version" value={__VELVET_VERSION__} />
      <Row label="Build" value={__VELVET_COMMIT__} />
      {serverVersion !== null && <Row label="Server" value={serverVersion} />}
      {older !== null && (
        <Alert severity="warning">
          The app and the server are on different versions. {older === "app" ? "Reload this page to update the app." : "The server needs an update."}
        </Alert>
      )}
      <Typography variant="body2">
        <Link href={SOURCE_URL} target="_blank" rel="noopener noreferrer">
          Source code
        </Link>
      </Typography>
      <Typography variant="body2">
        Open-source licenses:{" "}
        <Link href="/licenses-npm.txt" target="_blank" rel="noopener noreferrer">
          JavaScript
        </Link>
        {" · "}
        <Link href="/licenses-rust.txt" target="_blank" rel="noopener noreferrer">
          Rust
        </Link>
      </Typography>
      <Typography variant="body2" color="text.secondary">
        © 2026 Porple LLC
      </Typography>
    </>
  );
}
