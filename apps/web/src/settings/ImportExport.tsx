import { useState } from "react";
import { Alert, Box, Button, Typography } from "@mui/material";
import type { CommandOutput } from "../core/generated/CommandOutput";
import type { ImportReport } from "../core/generated/ImportReport";
import { localTz, todayYmd } from "../lib/dateLabels";
import { useEngine } from "../state/EngineProvider";

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

export function reportText(r: ImportReport): string {
  const summary = `${plural(r.lists_created, "list")} created, ${plural(r.tasks_created, "task")} created, ${plural(r.tasks_updated, "task")} updated, ${r.skipped} skipped`;
  return r.repeats.length > 0
    ? `${summary}
Re-create these repeats by hand: ${r.repeats.join(", ")}`
    : summary;
}

/** Import a Google Tasks export (Takeout `Tasks.json`) and export everything as JSON. */
export function ImportExport() {
  const engine = useEngine();
  const [report, setReport] = useState<ImportReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const run = async (f: () => Promise<void>) => {
    setBusy(true);
    setReport(null);
    setError(null);
    try {
      await f();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const importFile = (file: File) =>
    run(async () => {
      const json = await file.text();
      const out = await engine!.call<CommandOutput>({ op: "exec", command: { ImportGoogle: { json } } });
      if (typeof out === "object" && "Import" in out) setReport(out.Import);
    });

  const exportAll = () =>
    run(async () => {
      const out = await engine!.call<CommandOutput>({ op: "exec", command: "ExportJson" });
      if (typeof out !== "object" || !("Export" in out)) throw new Error("Export failed");
      const url = URL.createObjectURL(new Blob([out.Export], { type: "application/json" }));
      const a = document.createElement("a");
      a.href = url;
      a.download = `prio-export-${todayYmd(new Date(), localTz())}.json`;
      document.body.appendChild(a);
      a.click();
      a.remove();
      setTimeout(() => URL.revokeObjectURL(url), 10_000);
    });

  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1.5 }}>
      <Box sx={{ display: "flex", gap: 1, flexWrap: "wrap" }}>
        <Button component="label" variant="outlined" disabled={!engine || busy}>
          Import Google Tasks
          <input
            type="file"
            hidden
            accept=".json,application/json"
            aria-label="Google Tasks export file"
            onChange={(e) => {
              const file = e.target.files?.[0];
              e.target.value = ""; // the same file can be chosen again
              if (file) void importFile(file);
            }}
          />
        </Button>
        <Button variant="outlined" onClick={() => void exportAll()} disabled={!engine || busy}>
          Export
        </Button>
      </Box>
      {report && (
        <Typography data-testid="import-report" variant="body2" sx={{ whiteSpace: "pre-line" }}>
          {reportText(report)}
        </Typography>
      )}
      {error && <Alert severity="error">{error}</Alert>}
    </Box>
  );
}
