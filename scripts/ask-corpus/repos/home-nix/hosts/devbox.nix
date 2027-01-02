{ pkgs, ... }:
{
  networking.hostName = "devbox";
  time.timeZone = "Asia/Tokyo";

  services.openssh = {
    enable = true;
    settings.PasswordAuthentication = false;
    settings.PermitRootLogin = "no";
  };

  networking.firewall.allowedTCPPorts = [ 22 ];

  users.users.dev = {
    isNormalUser = true;
    extraGroups = [ "wheel" "docker" ];
    shell = pkgs.zsh;
  };

  virtualisation.docker.enable = true;
  system.stateVersion = "24.11";
}
