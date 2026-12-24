"use client";
import { useState } from "react";
import { Box, Button, Container, IconButton, Link, Stack, Tooltip, Typography } from "@mui/material";
import LockOutlined from "@mui/icons-material/LockOutlined";
import DnsOutlined from "@mui/icons-material/DnsOutlined";
import DevicesOutlined from "@mui/icons-material/DevicesOutlined";
import CloudOffOutlined from "@mui/icons-material/CloudOffOutlined";
import NotificationsActiveOutlined from "@mui/icons-material/NotificationsActiveOutlined";
import CodeOutlined from "@mui/icons-material/CodeOutlined";
import CheckCircleOutline from "@mui/icons-material/CheckCircleOutlined";
import ContentCopy from "@mui/icons-material/ContentCopy";
import Check from "@mui/icons-material/Check";
import ArrowForward from "@mui/icons-material/ArrowForward";
import { installSnippet, links, porple } from "@/links";

const sectionTitle = { fontSize: { xs: 30, md: 40 }, fontWeight: 500, letterSpacing: "-0.01em", lineHeight: 1.15 } as const;

const FEATURES = [
  {
    icon: <LockOutlined />,
    title: "End-to-end encrypted sync",
    body: "Your devices encrypt every change with your encryption key before it leaves them. The server only ever stores ciphertext.",
  },
  {
    icon: <DnsOutlined />,
    title: "Self-hosted, with accounts",
    body: "One Docker Compose file runs the web app and the server behind automatic HTTPS. Sign in with an email and password; your encryption key stays on your devices.",
  },
  {
    icon: <DevicesOutlined />,
    title: "Works with Taskwarrior",
    body: "Use Velvet on Android, the web or the command line, and Taskwarrior 3.6 or later as one more device. Changes sync both ways.",
  },
  {
    icon: <NotificationsActiveOutlined />,
    title: "Real reminders",
    body: "Dates and times with reminders, repeats, subtasks, stars, deadlines and as many lists as you need.",
  },
  {
    icon: <CloudOffOutlined />,
    title: "Local first",
    body: "Every device keeps its own copy of your tasks. Lose the connection and keep working: changes sync when you're back online.",
  },
  {
    icon: <CodeOutlined />,
    title: "Open source",
    body: "Licensed under the AGPL-3.0. Read the code, run it yourself, and help make it better.",
  },
];

export function Features() {
  return (
    <Box component="section" aria-labelledby="features-title" sx={{ py: { xs: 8, md: 12 } }}>
      <Container maxWidth="lg">
        <Typography id="features-title" component="h2" sx={{ ...sectionTitle, textAlign: "center" }}>
          Simple to use. Yours to run.
        </Typography>
        <Box sx={{ mt: { xs: 5, md: 7 }, display: "grid", gap: 2.5, gridTemplateColumns: { xs: "1fr", sm: "1fr 1fr", md: "repeat(3, 1fr)" } }}>
          {FEATURES.map((f) => (
            <Box
              key={f.title}
              sx={{
                p: { xs: 3, md: 3.5 },
                borderRadius: 2,
                bgcolor: "custom.card",
                border: "1px solid",
                borderColor: "divider",
              }}
            >
              <Box sx={{ display: "inline-flex", p: 1.25, borderRadius: 3, color: "primary.main", bgcolor: "custom.navSelected", "& svg": { color: "custom.navSelectedText" } }}>{f.icon}</Box>
              <Typography component="h3" sx={{ mt: 2, fontSize: 19, fontWeight: 500 }}>
                {f.title}
              </Typography>
              <Typography sx={{ mt: 1, color: "text.secondary", lineHeight: 1.6 }}>{f.body}</Typography>
            </Box>
          ))}
        </Box>
      </Container>
    </Box>
  );
}

const GOOGLE_POINTS = [
  "The Takeout import keeps your lists, subtasks, stars and reminder times.",
  "The layout will feel familiar: lists side by side, dates and stars where you expect them.",
  "Repeat rules aren't in Google's export, so the import lists your repeating tasks for you to set up again.",
];

export function ComingFromGoogleTasks() {
  return (
    <Box component="section" aria-labelledby="google-title" sx={{ py: { xs: 8, md: 12 }, bgcolor: "custom.card", borderBlock: 1, borderColor: "divider" }}>
      <Container maxWidth="lg" sx={{ display: "grid", gap: { xs: 4, md: 8 }, gridTemplateColumns: { xs: "1fr", md: "5fr 7fr" }, alignItems: "center" }}>
        <Box>
          <Typography id="google-title" component="h2" sx={sectionTitle}>
            Coming from Google&nbsp;Tasks?
          </Typography>
          <Typography sx={{ mt: 2, fontSize: 18, color: "text.secondary", lineHeight: 1.6 }}>
            Velvet is a self-hosted alternative to Google Tasks. Bring your tasks with you in a few clicks.
          </Typography>
        </Box>
        <Stack component="ul" spacing={2.5} sx={{ listStyle: "none", m: 0, p: 0 }}>
          {GOOGLE_POINTS.map((p) => (
            <Box component="li" key={p} sx={{ display: "flex", gap: 2, alignItems: "flex-start" }}>
              <CheckCircleOutline sx={{ color: "primary.main", mt: "2px", flexShrink: 0 }} />
              <Typography sx={{ fontSize: 17, lineHeight: 1.6 }}>{p}</Typography>
            </Box>
          ))}
        </Stack>
      </Container>
    </Box>
  );
}

export function Install() {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(installSnippet);
      setCopied(true);
      setTimeout(() => setCopied(false), 2000);
    } catch {
      // Clipboard blocked: the text is still selectable.
    }
  };
  return (
    <Box component="section" aria-labelledby="install-title" sx={{ py: { xs: 8, md: 12 } }}>
      <Container maxWidth="md" sx={{ textAlign: "center" }}>
        <Typography id="install-title" component="h2" sx={sectionTitle}>
          Up in three commands
        </Typography>
        <Typography sx={{ mt: 2, mx: "auto", maxWidth: 560, fontSize: 18, color: "text.secondary", lineHeight: 1.6 }}>
          On any machine with Docker and a domain pointing at it. Caddy takes care of the HTTPS certificate.
        </Typography>
        <Box sx={{ mt: 4, textAlign: "left", borderRadius: 2, overflow: "hidden", bgcolor: "#131313", color: "#e3e3e3", border: 1, borderColor: "divider" }}>
          <Box sx={{ display: "flex", alignItems: "center", justifyContent: "space-between", pl: { xs: 2.5, md: 3 }, pr: 1, py: 0.5, borderBottom: "1px solid #2b2b2b" }}>
            <Typography sx={{ fontSize: 13, color: "#c4c7c5" }}>Terminal</Typography>
            <Tooltip title={copied ? "Copied" : "Copy"}>
              <IconButton onClick={() => void copy()} aria-label={copied ? "Copied" : "Copy the commands"} size="small" sx={{ color: "#c4c7c5" }}>
                {copied ? <Check fontSize="small" /> : <ContentCopy fontSize="small" />}
              </IconButton>
            </Tooltip>
          </Box>
          <Box
            component="pre"
            tabIndex={0}
            aria-label="Install commands"
            sx={{ m: 0, p: { xs: 2.5, md: 3 }, overflowX: "auto", fontFamily: 'ui-monospace, "SF Mono", Menlo, Consolas, monospace', fontSize: { xs: 13, md: 14.5 }, lineHeight: 1.7 }}
          >
            <code>{installSnippet}</code>
          </Box>
        </Box>
        <Button href={links.selfHost} endIcon={<ArrowForward />} size="large" sx={{ mt: 3 }}>
          Read the self-hosting guide
        </Button>
      </Container>
    </Box>
  );
}

export function Footer() {
  return (
    <Box component="footer" sx={{ py: 5, borderTop: 1, borderColor: "divider" }}>
      <Container maxWidth="lg" sx={{ display: "flex", flexDirection: { xs: "column", sm: "row" }, gap: 2, justifyContent: "space-between", alignItems: { xs: "flex-start", sm: "center" } }}>
        <Typography sx={{ color: "text.secondary", fontSize: 14 }}>
          Velvet is open source under the{" "}
          <Link href={links.license} color="inherit">
            AGPL-3.0
          </Link>
          . It isn&apos;t affiliated with Taskwarrior or Google.
          <br />
          <Link href={porple} color="inherit">
            A Porple Product
          </Link>
          {" · © 2026 Porple LLC"}
        </Typography>
        <Stack direction="row" useFlexGap component="nav" aria-label="Footer" sx={{ flexWrap: "wrap", columnGap: 3, rowGap: 1, maxWidth: 380 }}>
          {[
            ["GitHub", links.github],
            ["Releases", links.releases],
            ["Docs", links.docs],
            ["Contributing", links.contributing],
            ["Support", links.support],
            ["Privacy", links.privacy],
            ["Terms", links.terms],
            ["Refunds", links.refunds],
          ].map(([label, href]) => (
            <Link key={label} href={href} color="text.secondary" underline="hover" sx={{ fontSize: 14 }}>
              {label}
            </Link>
          ))}
        </Stack>
      </Container>
    </Box>
  );
}
