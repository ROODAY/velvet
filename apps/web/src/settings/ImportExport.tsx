import { useState } from "react";
import { Alert, Box, Button, Dialog, DialogActions, DialogContent, DialogTitle, Typography } from "@mui/material";
import type { CommandOutput } from "../core/generated/CommandOutput";
import type { ImportReport } from "../core/generated/ImportReport";
import type { TwImportPreview } from "../core/generated/TwImportPreview";
import { localTz, todayYmd } from "../lib/dateLabels";
import type { EngineClient } from "../engine/client";
import { useEngine } from "../state/EngineProvider";
import { useHideUndo } from "../tasks/Snackbar";
import { errorText } from "../lib/errorText";

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

export function reportText(r: ImportReport): string {
  const summary = `${plural(r.lists_created, "list")} created, ${plural(r.tasks_created, "task")} created, ${plural(r.tasks_updated, "task")} updated, ${r.skipped} skipped`;
  return r.repeats.length > 0
    ? `${summary}
Re-create these repeats by hand: ${r.repeats.join(", ")}`
    : summary;
}

export function twPreviewText(p: TwImportPreview): string {
  return `${p.new_tasks} new, ${p.already_present} already here, ${p.unreadable.length} unreadable`;
}

export const twAddedText = (n: number): string => `Added ${plural(n, "task")}`;

/** Downloads every list and task as JSON: the Velvet backup (`velvet-export-<date>.json`) or Taskwarrior JSON (`velvet-taskwarrior-<date>.json`). */
export async function downloadExport(engine: EngineClient, kind: "backup" | "taskwarrior" = "backup"): Promise<void> {
  const out = await engine.call<CommandOutput>({ op: "exec", command: kind === "backup" ? "ExportJson" : "ExportTaskwarrior" });
  if (typeof out !== "object" || !("Export" in out)) throw new Error("Export failed");
  const url = URL.createObjectURL(new Blob([out.Export], { type: "application/json" }));
  const a = document.createElement("a");
  a.href = url;
  a.download = `velvet-${kind === "backup" ? "export" : "taskwarrior"}-${todayYmd(new Date(), localTz())}.json`;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
}

/** An Export button on its own, for the places that offer an export before something is lost. */
export function ExportButton() {
  const engine = useEngine();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const run = async () => {
    if (!engine) return;
    setBusy(true);
    setError(null);
    try {
      await downloadExport(engine);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Box sx={{ display: "flex", flexDirection: "column", gap: 1, alignItems: "flex-start" }}>
      <Button variant="outlined" onClick={() => void run()} disabled={!engine || busy}>
        Export
      </Button>
      {error && <Alert severity="error">{error}</Alert>}
    </Box>
  );
}

/** Import a Google Tasks export (Takeout `Tasks.json`) and export everything as JSON. */
export function ImportExport() {
  const engine = useEngine();
  const hideUndo = useHideUndo();
  const [report, setReport] = useState<ImportReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [twFile, setTwFile] = useState<{ json: string; preview: TwImportPreview } | null>(null);
  const [added, setAdded] = useState<string | null>(null);

  const run = async (f: () => Promise<void>) => {
    setBusy(true);
    setReport(null);
    setAdded(null);
    setError(null);
    try {
      await f();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const importFile = (file: File) =>
    run(async () => {
      const json = await file.text();
      hideUndo();
      const out = await engine!.call<CommandOutput>({ op: "exec", command: { ImportGoogle: { json } } });
      hideUndo(); // again: the command before this one may have answered, and shown its button, since
      if (typeof out === "object" && "Import" in out) setReport(out.Import);
    });

  const previewTw = (file: File) =>
    run(async () => {
      const json = await file.text();
      const out = await engine!.call<CommandOutput>({ op: "exec", command: { PreviewTaskwarriorImport: { json } } });
      if (typeof out === "object" && "TwPreview" in out) setTwFile({ json, preview: out.TwPreview });
    });

  const importTw = () => {
    const file = twFile;
    setTwFile(null);
    if (!file) return;
    void run(async () => {
      hideUndo();
      const out = await engine!.call<CommandOutput>({ op: "exec", command: { ImportTaskwarrior: { json: file.json } } });
      hideUndo(); // again: the command before this one may have answered, and shown its button, since
      if (typeof out === "object" && "TwPreview" in out) setAdded(twAddedText(out.TwPreview.new_tasks));
    });
  };

  const exportAll = (kind: "backup" | "taskwarrior") => run(() => downloadExport(engine!, kind));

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
        <Button component="label" variant="outlined" disabled={!engine || busy}>
          Import Taskwarrior JSON
          <input
            type="file"
            hidden
            accept=".json,application/json"
            aria-label="Taskwarrior export file"
            onChange={(e) => {
              const file = e.target.files?.[0];
              e.target.value = "";
              if (file) void previewTw(file);
            }}
          />
        </Button>
      </Box>
      <Box sx={{ display: "flex", gap: 1, flexWrap: "wrap", alignItems: "center" }}>
        <Typography variant="body2">Export</Typography>
        <Button variant="outlined" onClick={() => void exportAll("backup")} disabled={!engine || busy}>
          Velvet backup
        </Button>
        <Button variant="outlined" onClick={() => void exportAll("taskwarrior")} disabled={!engine || busy}>
          Taskwarrior JSON
        </Button>
      </Box>
      {added && (
        <Typography data-testid="import-added" role="status" variant="body2">
          {added}
        </Typography>
      )}
      <Dialog open={twFile !== null} onClose={() => setTwFile(null)} aria-labelledby="tw-preview-title">
        <DialogTitle id="tw-preview-title">Import Taskwarrior JSON</DialogTitle>
        <DialogContent>
          {twFile && (
            <>
              <Typography data-testid="tw-preview">{twPreviewText(twFile.preview)}</Typography>
              {twFile.preview.unreadable.length > 0 && (
                <details>
                  <summary>Unreadable</summary>
                  {twFile.preview.unreadable.map((u, i) => (
                    <Typography key={i} variant="body2">
                      {u}
                    </Typography>
                  ))}
                </details>
              )}
            </>
          )}
        </DialogContent>
        <DialogActions>
          <Button onClick={() => setTwFile(null)}>Cancel</Button>
          <Button onClick={importTw} disabled={!twFile || twFile.preview.new_tasks === 0}>
            Import
          </Button>
        </DialogActions>
      </Dialog>
      {report && (
        <Typography data-testid="import-report" variant="body2" sx={{ whiteSpace: "pre-line" }}>
          {reportText(report)}
        </Typography>
      )}
      {error && <Alert severity="error">{error}</Alert>}
    </Box>
  );
}
