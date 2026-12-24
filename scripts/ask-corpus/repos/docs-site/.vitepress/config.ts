import { defineConfig } from "vitepress";

export default defineConfig({
  lang: "ja-JP",
  title: "Shop Docs",
  cleanUrls: true,
  themeConfig: {
    sidebar: [
      { text: "はじめに", link: "/guide/start" },
      { text: "返金", link: "/guide/refund" },
      { text: "障害のとき", link: "/guide/incident" },
    ],
    search: { provider: "local" },
  },
});
