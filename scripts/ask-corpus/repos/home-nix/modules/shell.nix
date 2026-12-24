{ pkgs, ... }:
{
  programs.zsh.enable = true;
  programs.tmux = {
    enable = true;
    escapeTime = 10;
    historyLimit = 50000;
  };
  environment.systemPackages = with pkgs; [ git ripgrep fd jq gh ];
}
