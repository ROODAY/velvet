"use client";
import { Box, Button, Container, Stack, Typography } from "@mui/material";
import Android from "@mui/icons-material/Android";
import Dns from "@mui/icons-material/DnsOutlined";
import webLight from "@docs/images/web-board_light.png";
import webDark from "@docs/images/web-board_dark.png";
import phoneLight from "@docs/images/phone-home_light.png";
import phoneDark from "@docs/images/phone-home_dark.png";
import { links } from "@/links";
import { Screenshot } from "./Screenshot";

// Both screenshots sit in a box of fixed proportions, so the overlap scales with the page and never overflows.
// Web 2880x1360, phone 1082x2402. Sizes below are % of the box width (left/width) or height (top).
const WEB_ASPECT = 2880 / 1360;
const PHONE_ASPECT = 1082 / 2402;
function layout(web: number, phone: number, phoneTop: number) {
  const webH = web / WEB_ASPECT; // as a fraction of the box width
  const phoneH = phone / PHONE_ASPECT;
  const top = webH * phoneTop;
  const boxH = Math.max(webH, top + phoneH);
  return { web: `${web * 100}%`, phone: `${phone * 100}%`, top: `${(top / boxH) * 100}%`, aspect: `1 / ${boxH}` };
}
const small = layout(0.8, 0.28, 0.3);
const large = layout(0.86, 0.2, 0.22);

export function Hero() {
  return (
    <Box component="section" sx={{ position: "relative", overflow: "hidden", pt: { xs: 7, md: 11 }, pb: { xs: 6, md: 10 } }}>
      <Container maxWidth="lg" sx={{ textAlign: "center" }}>
        <Typography component="h1" sx={{ fontSize: { xs: 40, sm: 60, md: 76 }, fontWeight: 500, lineHeight: 1.05, letterSpacing: "-0.02em" }}>
          Your tasks.{" "}
          <Box component="span" sx={{ color: "primary.main", whiteSpace: "nowrap" }}>
            Your server.
          </Box>
        </Typography>
        <Typography component="p" sx={{ mt: 3, mx: "auto", maxWidth: 640, fontSize: { xs: 18, md: 21 }, color: "text.secondary", lineHeight: 1.5 }}>
          A simple to-do app for your phone and browser that works with Taskwarrior. End-to-end encrypted sync. Self-hosted in minutes. Open source.
        </Typography>
        <Stack direction={{ xs: "column", sm: "row" }} spacing={1.5} sx={{ mt: 4.5, justifyContent: "center", alignItems: "center" }}>
          <Button variant="contained" size="large" href={links.selfHost} startIcon={<Dns />} sx={{ px: 3, py: 1.25, borderRadius: 999, fontSize: 16, boxShadow: "none" }}>
            Self-host Velvet
          </Button>
          <Button variant="outlined" size="large" href={links.latestRelease} startIcon={<Android />} sx={{ px: 3, py: 1.25, borderRadius: 999, fontSize: 16 }}>
            Download for Android
          </Button>
        </Stack>

        <Box
          sx={{
            position: "relative",
            mt: { xs: 6, md: 9 },
            mx: "auto",
            maxWidth: 1120,
            aspectRatio: { xs: small.aspect, sm: large.aspect },
          }}
        >
          {/* Soft glow behind the screenshots. */}
          <Box
            aria-hidden
            sx={(t) => ({
              position: "absolute",
              inset: "-10% -5%",
              background: "radial-gradient(closest-side, rgba(124,58,237,0.18), transparent)",
              filter: "blur(40px)",
              ...t.applyStyles("dark", { background: "radial-gradient(closest-side, rgba(167,139,250,0.22), transparent)" }),
            })}
          />
          <Screenshot
            light={webLight}
            dark={webDark}
            alt="Velvet's web app: My Tasks, Work and Groceries side by side, with dates, times, repeats, deadlines, subtasks and stars"
            sizes="(min-width: 1200px) 960px, 86vw"
            priority
            sx={(t) => ({
              position: "absolute",
              left: 0,
              top: 0,
              width: { xs: small.web, sm: large.web },
              borderRadius: { xs: 1.5, md: 2.5 },
              border: "1px solid",
              borderColor: "divider",
              boxShadow: "0 24px 60px rgba(31,31,31,0.18)",
              ...t.applyStyles("dark", { boxShadow: "0 24px 60px rgba(0,0,0,0.55)" }),
            })}
          />
          <Screenshot
            light={phoneLight}
            dark={phoneDark}
            alt="Velvet on Android: the My Tasks list with today's tasks, a repeating task and a trip with subtasks"
            sizes="(min-width: 1200px) 230px, 28vw"
            priority
            sx={(t) => ({
              position: "absolute",
              right: 0,
              top: { xs: small.top, sm: large.top },
              width: { xs: small.phone, sm: large.phone },
              borderRadius: { xs: "14px", sm: "22px", md: "28px" },
              border: { xs: "3px solid #2b2b2b", md: "6px solid #2b2b2b" },
              boxShadow: "0 24px 60px rgba(31,31,31,0.28)",
              ...t.applyStyles("dark", { borderColor: "#444746", boxShadow: "0 24px 60px rgba(0,0,0,0.6)" }),
            })}
          />
        </Box>
      </Container>
    </Box>
  );
}
