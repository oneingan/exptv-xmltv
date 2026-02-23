# exptv-xmltv

Small Rust service that fetches EXP TV's website guide and serves a rolling XMLTV (`/xmltv.xml`).

The upstream guide is embedded in JavaScript files on `https://exptv.org/` (UTC time).

## Run (Nix)

```sh
nix run . -- --listen 127.0.0.1:3000
```

Then:

```sh
curl -s http://127.0.0.1:3000/xmltv.xml | head
```

## Config

CLI args (also available as env vars):

- `--listen` / `EXPTV_XMLTV_LISTEN` (default: `127.0.0.1:3000`)
- `--base-url` / `EXPTV_XMLTV_BASE_URL` (default: `https://exptv.org`)
- `--horizon-days` / `EXPTV_XMLTV_HORIZON_DAYS` (default: `7`)
- `--refresh-secs` / `EXPTV_XMLTV_REFRESH_SECS` (default: `3600`)
- `--time-offset-secs` / `EXPTV_XMLTV_TIME_OFFSET_SECS` (default: `0`)

## NixOS service

If you use flakes, add this repo as an input and enable the module:

```nix
{
  inputs.exptv-xmltv.url = "path:/path/to/exptv-xmltv";

  outputs = { self, nixpkgs, exptv-xmltv, ... }:
  {
    nixosConfigurations.yourHost = nixpkgs.lib.nixosSystem {
      system = "x86_64-linux";
      modules = [
        exptv-xmltv.nixosModules.default
        ({ config, ... }: {
          services.exptv-xmltv = {
            enable = true;
            listen = "0.0.0.0:3000";
          };
        })
      ];
    };
  };
}
```

## Endpoints

- `GET /xmltv.xml` XMLTV output
- `GET /healthz` returns 200 once the guide is loaded
