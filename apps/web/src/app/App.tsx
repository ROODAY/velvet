import { Alert, Box, CssBaseline, ThemeProvider, useMediaQuery } from "@mui/material";
import { AdapterDayjs } from "@mui/x-date-pickers/AdapterDayjs";
import { LocalizationProvider } from "@mui/x-date-pickers/LocalizationProvider";
import type { EngineClient } from "../engine/client";
import type { ListSummary } from "../core/generated/ListSummary";
import { useEngineError, useView } from "../state/EngineProvider";
import { usePrefs } from "../state/prefs";
import { makeTheme } from "../theme";
import { SnackProvider } from "../tasks/Snackbar";
import { Board } from "./Board";
import { Sidebar } from "./Sidebar";
import { TopBar } from "./TopBar";
import { useRoute } from "./routes";

const fetchLists = (c: EngineClient) => c.call<ListSummary[]>({ op: "lists" });

export function App() {
  const [prefs, setPrefs] = usePrefs();
  const systemDark = useMediaQuery("(prefers-color-scheme: dark)");
  const mode = prefs.theme === "system" ? (systemDark ? "dark" : "light") : prefs.theme;
  const theme = makeTheme(mode);

  return (
    <ThemeProvider theme={theme}>
      <CssBaseline />
      <LocalizationProvider dateAdapter={AdapterDayjs}>
        <SnackProvider>
          <Shell sidebarOpen={prefs.sidebarOpen} onMenu={() => setPrefs({ sidebarOpen: !prefs.sidebarOpen })} />
        </SnackProvider>
      </LocalizationProvider>
    </ThemeProvider>
  );
}

function Shell({ sidebarOpen, onMenu }: { sidebarOpen: boolean; onMenu: () => void }) {
  const { data: lists, error } = useView(fetchLists);
  const engineError = useEngineError();
  const route = useRoute();
  const failure = engineError ?? error;
  return (
    <Box sx={{ height: "100vh", display: "flex", flexDirection: "column" }}>
      <TopBar onMenu={onMenu} />
      {failure && <Alert severity="error">{failure.message}</Alert>}
      <Box sx={{ flex: 1, minHeight: 0, display: "flex" }}>
        {sidebarOpen && <Sidebar lists={lists} />}
        <Board view={route === "/starred" ? "starred" : "all"} lists={lists} />
      </Box>
    </Box>
  );
}
