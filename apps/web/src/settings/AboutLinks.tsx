import { Link, Typography } from "@mui/material";

export const SOURCE_URL = "https://github.com/ROODAY/prio";

// The web app has no version of its own (package.json stays 0.0.0), so the About section shows only the links.
export function AboutLinks() {
  return (
    <>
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
    </>
  );
}
