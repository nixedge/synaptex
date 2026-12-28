# Run with: nix eval --impure --json --file tests/router-network.nix
let
  flake = builtins.getFlake (toString ../.);
  lib = flake.inputs.nixpkgs.lib;
  system = builtins.currentSystem;
  mkSystem = extra: lib.nixosSystem {
    inherit system;
    modules = [
      flake.nixosModules.synaptex-router
      {
        system.stateVersion = "25.11";
        boot.loader.grub.enable = false;
        fileSystems."/" = {device = "none"; fsType = "tmpfs";};
        services.synaptex-router = {
          enable = true;
          package = flake.packages.${system}.synaptex-router;
        };
      }
      extra
    ];
  };
  networkModule = {
    networking.domain = "home.arpa";
    networking.nftables.enable = true;
    networking.interfaces.br-iot.ipv4.addresses = [
      {address = "10.40.8.1"; prefixLength = 24;}
      {address = "192.168.3.1"; prefixLength = 24;}
    ];
    services.synaptex-router = {
      managedInterface = "br-iot";
      keaSocket = "/run/synaptex-router/kea-hook.sock";
      keaIotRelay = ["10.40.8.1"];
      keaSubnetId = 10408;
      managedExcludedIPs = ["10.40.8.21" "10.40.8.22"];
    };
  };
  configured = mkSystem networkModule;
  generic = mkSystem {networking.domain = "home.arpa";};
  ambiguous = mkSystem ({...}: {
    imports = [networkModule];
    networking.interfaces.br-iot.ipv4.addresses = [
      {address = "10.40.8.2"; prefixLength = 24;}
    ];
  });
  explicit = mkSystem ({...}: {
    imports = [networkModule];
    networking.interfaces.br-iot.ipv4.addresses = [
      {address = "10.40.8.2"; prefixLength = 24;}
    ];
    services.synaptex-router.managedRouterAddress = "10.40.8.1";
  });
  incomplete = mkSystem ({...}: {
    imports = [networkModule];
    services.synaptex-router.localDomain = lib.mkForce null;
  });
  service = host: host.config.systemd.services.synaptex-router;
  failedAssertions = host: builtins.filter (a: !a.assertion) host.config.assertions;
  command = (service configured).serviceConfig.ExecStart;
in
assert configured.config.services.synaptex-router.managedRouterAddress == "10.40.8.1";
assert configured.config.services.synaptex-router.localDomain == "home.arpa";
assert !(configured.options.services.synaptex-router ? printerConfig);
assert !(lib.hasInfix "--printer-config" command);
assert lib.hasInfix "--managed-interface br-iot" command;
assert lib.hasInfix "--managed-router-address 10.40.8.1" command;
assert lib.hasInfix "--local-domain home.arpa" command;
assert lib.hasInfix "--managed-excluded-ip 10.40.8.21" command;
assert lib.hasInfix "--managed-excluded-ip 10.40.8.22" command;
assert builtins.elem "CAP_NET_ADMIN" (service configured).serviceConfig.CapabilityBoundingSet;
assert builtins.elem "AF_NETLINK" (service configured).serviceConfig.RestrictAddressFamilies;
assert builtins.any (p: lib.hasInfix "nftables" (toString p)) (service configured).path;
assert !(builtins.elem "CAP_NET_ADMIN" (service generic).serviceConfig.CapabilityBoundingSet);
assert !(builtins.elem "AF_NETLINK" (service generic).serviceConfig.RestrictAddressFamilies);
assert !(lib.hasInfix "--managed-interface" (service generic).serviceConfig.ExecStart);
assert failedAssertions configured == [];
assert failedAssertions generic == [];
assert ambiguous.config.services.synaptex-router.managedRouterAddress == null;
assert builtins.length (failedAssertions ambiguous) > 0;
assert explicit.config.services.synaptex-router.managedRouterAddress == "10.40.8.1";
assert failedAssertions explicit == [];
assert builtins.length (failedAssertions incomplete) > 0;
{
  configuredAddress = configured.config.services.synaptex-router.managedRouterAddress;
  localDomain = configured.config.services.synaptex-router.localDomain;
  fileFreeRegistration = true;
  genericServiceCompatible = true;
  ambiguousAddressRejected = true;
  explicitAddressSupported = true;
  incompleteContextRejected = true;
}
