{
  description = "EXP TV XMLTV service";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-utils.url = "github:numtide/flake-utils";
    crane.url = "github:ipetkov/crane";
  };

  outputs =
    {
      self,
      nixpkgs,
      flake-utils,
      crane,
    }:
    flake-utils.lib.eachDefaultSystem (
      system:
      let
        pkgs = import nixpkgs { inherit system; };
        craneLib = crane.mkLib pkgs;
        src = craneLib.cleanCargoSource ./.;

        commonArgs = {
          inherit src;
          strictDeps = true;
        };

        cargoArtifacts = craneLib.buildDepsOnly commonArgs;

        exptv-xmltv = craneLib.buildPackage (
          commonArgs
          // {
            inherit cargoArtifacts;
            pname = "exptv-xmltv";
            version = "0.1.0";
          }
        );
      in
      {
        packages.default = exptv-xmltv;
        apps.default = flake-utils.lib.mkApp { drv = exptv-xmltv; };

        devShells.default = pkgs.mkShell {
          packages = [
            pkgs.cargo
            pkgs.rustc
            pkgs.clippy
            pkgs.rustfmt
            pkgs.rust-analyzer
          ];
        };
      }
    )
    // {
      nixosModules.default =
        {
          config,
          lib,
          pkgs,
          ...
        }:
        let
          cfg = config.services.exptv-xmltv;
        in
        {
          options.services.exptv-xmltv = {
            enable = lib.mkEnableOption "Serve EXP TV XMLTV";

            package = lib.mkOption {
              type = lib.types.package;
              default = self.packages.${pkgs.system}.default;
              description = "Package providing the exptv-xmltv binary.";
            };

            listen = lib.mkOption {
              type = lib.types.str;
              default = "127.0.0.1:3000";
              description = "Listen address (SocketAddr).";
            };

            baseUrl = lib.mkOption {
              type = lib.types.str;
              default = "https://exptv.org";
              description = "Base URL for fetching the EXP TV guide.";
            };

            horizonDays = lib.mkOption {
              type = lib.types.int;
              default = 7;
              description = "How many days of EPG to include.";
            };

            refreshSecs = lib.mkOption {
              type = lib.types.int;
              default = 3600;
              description = "How often to refresh the upstream guide.";
            };

            timeOffsetSecs = lib.mkOption {
              type = lib.types.int;
              default = 0;
              description = "Shift XMLTV programme timestamps by this many seconds (can be negative).";
            };
          };

          config = lib.mkIf cfg.enable {
            systemd.services.exptv-xmltv = {
              description = "EXP TV XMLTV service";
              wantedBy = [ "multi-user.target" ];
              after = [ "network-online.target" ];
              wants = [ "network-online.target" ];

              serviceConfig = {
                ExecStart =
                  "${cfg.package}/bin/exptv-xmltv "
                  + "--listen ${cfg.listen} "
                  + "--base-url ${cfg.baseUrl} "
                  + "--horizon-days ${toString cfg.horizonDays} "
                  + "--refresh-secs ${toString cfg.refreshSecs} "
                  + "--time-offset-secs ${toString cfg.timeOffsetSecs}";

                DynamicUser = true;
                Restart = "on-failure";
                RestartSec = 5;

                NoNewPrivileges = true;
                PrivateTmp = true;
                PrivateDevices = true;
                ProtectSystem = "strict";
                ProtectHome = true;
                ProtectControlGroups = true;
                ProtectKernelTunables = true;
                ProtectKernelModules = true;
                LockPersonality = true;
                MemoryDenyWriteExecute = true;
                RestrictNamespaces = true;
                RestrictRealtime = true;
                RestrictSUIDSGID = true;
                SystemCallArchitectures = "native";
              };
            };
          };
        };
    };
}
