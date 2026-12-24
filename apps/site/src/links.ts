// Outbound links in one place. "Docs" points at the repository until the docs have a site of their own.
// Porple LLC, who makes Velvet.
export const porple = "https://porple.software";
const repo = "https://github.com/porplehq/velvet";

export const links = {
  github: repo,
  docs: `${repo}#readme`,
  selfHost: `${repo}/blob/main/docs/self-hosting.md`,
  releases: `${repo}/releases`,
  latestRelease: `${repo}/releases/latest`,
  license: `${repo}/blob/main/LICENSE`,
  contributing: `${repo}/blob/main/CONTRIBUTING.md`,
};

export const installSnippet = `curl -fsSL -O https://raw.githubusercontent.com/porplehq/velvet/main/deploy/docker-compose.yml \\
           -O https://raw.githubusercontent.com/porplehq/velvet/main/deploy/Caddyfile
echo "VELVET_DOMAIN=tasks.example.com" > .env
docker compose up -d`;
