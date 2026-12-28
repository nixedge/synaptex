{
  flake = {config, ...}: {
    nixosModules = {
      synaptex-router = {
        lib,
        pkgs,
        config,
        ...
      }: let
        cfg = config.services.synaptex-router;
        hasManagedPolicy = cfg.managedInterface != null;
        managedAddresses =
          if cfg.managedInterface == null then []
          else lib.filter (address: lib.hasPrefix "${cfg.managedSubnet}." address.address)
            (config.networking.interfaces.${cfg.managedInterface}.ipv4.addresses or []);
      in {
        options.services.synaptex-router = {
          enable = lib.mkEnableOption "Synaptex router daemon (firewall, DHCP, device discovery)";

          package = lib.mkPackageOption pkgs "synaptex-router" {};

          listenAddress = lib.mkOption {
            type = lib.types.str;
            default = "[::]:50052";
            description = "Address for the gRPC service to listen on.";
          };

          certFile = lib.mkOption {
            type = lib.types.nullOr lib.types.path;
            default = null;
            description = ''
              Path to the TLS certificate PEM. If null, a self-signed certificate is
              auto-generated on first run and written to the state directory.
            '';
          };

          keyFile = lib.mkOption {
            type = lib.types.nullOr lib.types.path;
            default = null;
            description = ''
              Path to the TLS private key PEM. Must be set together with certFile.
            '';
          };

          clientCaFile = lib.mkOption {
            type = lib.types.nullOr lib.types.path;
            default = null;
            description = ''
              Path to the client CA certificate PEM for mTLS. When set, only clients
              presenting a certificate signed by this CA are accepted (e.g. synaptex-core's cert).
            '';
          };

          dbPath = lib.mkOption {
            type = lib.types.path;
            default = "/var/lib/synaptex-router/db";
            description = "Directory for the sled database (discovered device records).";
          };

          interfaces = lib.mkOption {
            type = lib.types.listOf lib.types.str;
            default = [];
            example = ["br-iot" "br-lan"];
            description = ''
              Network interfaces to bind for Tuya UDP discovery (ports 6666/6667).
              Empty list binds on all interfaces.
            '';
          };

          # ── Kea DHCP integration ──────────────────────────────────────────────

          keaSocket = lib.mkOption {
            type = lib.types.nullOr lib.types.str;
            default = null;
            example = "/run/synaptex-router/kea-hook.sock";
            description = ''
              Unix socket path for the Kea hook shim to connect to.
              When set, the daemon classifies DHCP packets forwarded by the shim.
              Must match the "socket" parameter in the kea-dhcp4.conf hooks-libraries entry.
              Requires keaIotRelay to also be set.
            '';
          };

          keaIotRelay = lib.mkOption {
            type = lib.types.listOf lib.types.str;
            default = [];
            example = ["10.40.8.1"];
            description = ''
              Relay agent IP(s) for the IoT VLAN (giaddr values).
              Only DHCP requests arriving via these relay IPs are classified as IOT_DEVICE.
            '';
          };


          keaSubnetId = lib.mkOption {
            type = lib.types.int;
            default = 0;
            example = 10408;
            description = ''
              Kea DHCPv4 subnet-id for managed reservations.
              Must match the subnet-id in kea-dhcp4.conf for the IoT VLAN subnet.
            '';
          };

          # ── Managed IP allocation ─────────────────────────────────────────────

          managedSubnet = lib.mkOption {
            type = lib.types.str;
            default = "10.40.8";
            example = "192.168.10";
            description = ''
              First three octets of the subnet synaptex manages IP allocation within.
              Synaptex allocates addresses between managedHostStart and managedHostEnd
              and pushes them to Kea as reservations.
            '';
          };

          managedHostStart = lib.mkOption {
            type = lib.types.int;
            default = 21;
            description = ''
              First host octet synaptex may allocate within the managed subnet.
            '';
          };

          managedHostEnd = lib.mkOption {
            type = lib.types.int;
            default = 223;
            description = ''
              Last host octet synaptex may allocate within the managed subnet (inclusive).
            '';
          };

          managedExcludedIPs = lib.mkOption {
            type = lib.types.listOf lib.types.str;
            default = [];
            description = ''
              Addresses inside the managed pool reserved outside Synaptex, including
              every address in any overlapping dynamic pool. Applies to all managed
              device types. Existing persisted assignments cannot be overwritten.
            '';
          };

          managedInterface = lib.mkOption {
            type = lib.types.nullOr lib.types.str;
            default = null;
            example = "br-iot";
            description = ''
              L2 interface for managed-device policy enforcement. The original device
              MAC must be visible here. Independent of the discovery interfaces list.
              Required for isolated device profiles such as Rinkhals printers.
            '';
          };

          managedRouterAddress = lib.mkOption {
            type = lib.types.nullOr lib.types.str;
            default = if builtins.length managedAddresses == 1 then (builtins.head managedAddresses).address else null;
            defaultText = "the sole IPv4 address in managedSubnet on managedInterface, or null";
            description = ''
              Router IPv4 address on the managed network, providing DHCP/DNS/NTP.
              Defaults from the configured NixOS interface when unambiguous; specify
              explicitly for dynamically configured or otherwise ambiguous interfaces.
              A relay address is not assumed to be the local enforcement router.
            '';
          };

          localDomain = lib.mkOption {
            type = lib.types.nullOr lib.types.str;
            default = config.networking.domain;
            defaultText = lib.literalExpression "config.networking.domain";
            description = "Existing local DNS domain for managed-device names, without a trailing dot.";
          };

          openFirewall = lib.mkOption {
            type = lib.types.bool;
            default = false;
            description = "Open the gRPC port in the firewall.";
          };

          logLevel = lib.mkOption {
            type = lib.types.str;
            default = "info";
            example = "synaptex_router=debug,info";
            description = ''
              Value for the RUST_LOG environment variable.  Accepts any tracing
              filter directive, e.g. "debug", "synaptex_router=debug,warn".
            '';
          };

          keaHookSrc = lib.mkOption {
            type = lib.types.nullOr lib.types.path;
            default = null;
            example = "inputs.synaptex + \"/src/kea-hook\"";
            description = ''
              Path to the synaptex kea-hook source tree (the directory containing
              CMakeLists.txt).  When set, the hook is compiled against the
              system's kea package and injected into kea's store path so Kea's
              hook library security check accepts it.

              Set this to <literal>inputs.synaptex + "/src/kea-hook"</literal>
              in your configuration.  The hook must be compiled against the
              same kea version as the running binary (KEA_HOOKS_VERSION must
              match), which this overlay guarantees by using prev.kea as the
              build input.

              Leave null to skip the overlay (hook not installed).
            '';
          };
        };

        config = lib.mkIf cfg.enable {
          assertions = [
            {
              assertion = (cfg.certFile == null) == (cfg.keyFile == null);
              message = "services.synaptex-router: certFile and keyFile must both be set or both be null.";
            }
            {
              assertion = cfg.keaSocket == null || cfg.keaIotRelay != [];
              message = "services.synaptex-router: keaIotRelay must be set when keaSocket is configured.";
            }
            {
              assertion = hasManagedPolicy == (cfg.managedRouterAddress != null);
              message = "services.synaptex-router: managedInterface and managedRouterAddress must be set together (an unambiguous NixOS interface address supplies the default).";
            }
            {
              assertion = !hasManagedPolicy || (cfg.localDomain != null && cfg.keaSocket != null && cfg.keaSubnetId > 0 && config.networking.nftables.enable);
              message = "services.synaptex-router: managed-device policy requires localDomain, Kea socket/subnet ID and networking.nftables.enable.";
            }
          ];

          networking.firewall.allowedTCPPorts = lib.mkIf cfg.openFirewall [50052];

          # Bundle synaptex_hook.so into the consumer's kea store path when
          # keaHookSrc is set.  Kea 2.5+ validates that hook libraries reside
          # under its own installation prefix (a compile-time constant).
          # Building against prev.kea guarantees KEA_HOOKS_VERSION matches.
          nixpkgs.overlays = lib.mkIf (cfg.keaHookSrc != null) [
            (_final: prev: {
              kea = prev.kea.overrideAttrs (old: let
                keaHook = prev.stdenv.mkDerivation {
                  pname = "synaptex-kea-hook";
                  version = "0.1.0";
                  # builtins.path produces a content-addressed store path whose
                  # hash depends only on the directory contents, not the source
                  # flake's store path.  Without this, any synaptex commit would
                  # change cfg.keaHookSrc's store prefix and trigger a kea rebuild
                  # even when the kea-hook files are unchanged.
                  src = builtins.path {
                    name = "synaptex-kea-hook-src";
                    path = cfg.keaHookSrc;
                  };
                  nativeBuildInputs = [prev.cmake];
                  buildInputs = [prev.kea prev.boost];
                  cmakeFlags = ["-DKEA_INCLUDE_DIR=${prev.kea}/include/kea"];
                  installPhase = ''
                    runHook preInstall
                    install -Dm755 synaptex_hook.so \
                      $out/lib/kea/hooks/synaptex_hook.so
                    runHook postInstall
                  '';
                };
              in {
                postInstall =
                  (old.postInstall or "")
                  + ''
                    install -Dm755 ${keaHook}/lib/kea/hooks/synaptex_hook.so \
                      $out/lib/kea/hooks/synaptex_hook.so
                  '';
              });
            })
          ];

          systemd.services.synaptex-router = {
            description = "Synaptex router daemon";
            wantedBy = ["multi-user.target"];
            after = ["network-online.target" "kea-dhcp4.service" "nftables.service"];
            wants = ["network-online.target"];
            path = lib.optionals hasManagedPolicy [pkgs.nftables];

            serviceConfig = let
              stateDir = "/var/lib/synaptex-router";
            in {
              ExecStart = lib.concatStringsSep " " (
                [
                  "${cfg.package}/bin/synaptex-router"
                  "--listen ${cfg.listenAddress}"
                  "--db ${cfg.dbPath}"
                  "--managed-subnet ${cfg.managedSubnet}"
                  "--managed-host-start ${toString cfg.managedHostStart}"
                  "--managed-host-end ${toString cfg.managedHostEnd}"
                ]
                ++ lib.optionals (cfg.certFile != null) [
                  "--cert ${cfg.certFile}"
                  "--key ${cfg.keyFile}"
                ]
                ++ lib.optionals (cfg.certFile == null) [
                  "--cert ${stateDir}/router.crt"
                  "--key ${stateDir}/router.key"
                ]
                ++ lib.optionals (cfg.clientCaFile != null) [
                  "--client-ca ${cfg.clientCaFile}"
                ]
                ++ lib.optionals (cfg.interfaces != []) [
                  "--interfaces ${lib.concatStringsSep "," cfg.interfaces}"
                ]
                ++ lib.optionals (cfg.keaSocket != null) [
                  "--kea-socket ${cfg.keaSocket}"
                  "--kea-iot-relay ${lib.concatStringsSep "," cfg.keaIotRelay}"
                ]
                ++ lib.optionals (cfg.keaSocket != null && cfg.keaSubnetId != 0) [
                  "--kea-subnet-id ${toString cfg.keaSubnetId}"
                ]
                ++ lib.optionals hasManagedPolicy [
                  "--managed-interface ${lib.escapeShellArg cfg.managedInterface}"
                ]
                ++ lib.optionals (cfg.managedRouterAddress != null) [
                  "--managed-router-address ${lib.escapeShellArg cfg.managedRouterAddress}"
                ]
                ++ lib.optionals (cfg.localDomain != null) [
                  "--local-domain ${lib.escapeShellArg cfg.localDomain}"
                ]
                ++ map (ip: "--managed-excluded-ip ${lib.escapeShellArg ip}") cfg.managedExcludedIPs
              );

              Environment = ["RUST_LOG=${cfg.logLevel}"];

              DynamicUser = true;
              StateDirectory = "synaptex-router";
              StateDirectoryMode = "0750";
              # Socket for the Kea hook shim lives here.
              RuntimeDirectory = "synaptex-router";
              RuntimeDirectoryMode = "0755";
              # Needed to chown the hook socket to group "kea" after binding.
              SupplementaryGroups = ["kea"];

              Restart = "on-failure";
              RestartSec = "5s";

              # Needs CAP_NET_RAW for SO_BINDTODEVICE and raw UDP.
              AmbientCapabilities = ["CAP_NET_RAW"] ++ lib.optionals hasManagedPolicy ["CAP_NET_ADMIN"];
              CapabilityBoundingSet = ["CAP_NET_RAW"] ++ lib.optionals hasManagedPolicy ["CAP_NET_ADMIN"];

              # Hardening
              NoNewPrivileges = true;
              ProtectSystem = "strict";
              ProtectHome = true;
              PrivateTmp = true;
              ProtectKernelTunables = true;
              ProtectKernelModules = true;
              ProtectControlGroups = true;
              # AF_UNIX needed for the kea hook classification/cmd socket.
              RestrictAddressFamilies = ["AF_INET" "AF_INET6" "AF_UNIX"] ++ lib.optionals hasManagedPolicy ["AF_NETLINK"];
              LockPersonality = true;
              RestrictRealtime = true;
              SystemCallFilter = ["@system-service" "@network-io"];
            };
          };
        };
      };
    };
  };
}
