import { useEffect, useState } from "react";
import { Button } from "@mui/material";

/** Copies `text` to the clipboard and says "Copied" for 2 s. A blocked clipboard does nothing: the text is selectable. */
export function CopyButton({ text, label = "Copy" }: { text: string; label?: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const t = setTimeout(() => setCopied(false), 2000);
    return () => clearTimeout(t);
  }, [copied]);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
    } catch {
      // Blocked: nothing to say (and nothing logged, the text may be a secret).
    }
  };
  return (
    <Button onClick={() => void copy()} sx={{ flexShrink: 0 }}>
      {copied ? "Copied" : label}
    </Button>
  );
}
