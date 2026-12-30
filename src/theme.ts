// 面板配色(跟随系统明暗)。面板窗透明 + backdrop hud,底色用半透明色让材质透出来。

export interface ThemeColors {
  surface: string;
  surfaceBorder: string;
  text: string;
  muted: string;
  badgeBg: string;
  badgeText: string;
  selectedBg: string;
  inputBg: string;
  inputBorder: string;
  inputPlaceholder: string;
}

export const LIGHT_THEME: ThemeColors = {
  surface: "rgba(250, 250, 252, 0.80)",
  surfaceBorder: "rgba(0, 0, 0, 0.10)",
  text: "#1c1c1e",
  muted: "rgba(60, 60, 67, 0.62)",
  badgeBg: "rgba(0, 0, 0, 0.06)",
  badgeText: "rgba(60, 60, 67, 0.78)",
  selectedBg: "rgba(0, 122, 255, 0.18)",
  inputBg: "rgba(255, 255, 255, 0.72)",
  inputBorder: "rgba(0, 0, 0, 0.12)",
  inputPlaceholder: "rgba(60, 60, 67, 0.5)",
};

export const DARK_THEME: ThemeColors = {
  surface: "rgba(28, 28, 30, 0.78)",
  surfaceBorder: "rgba(255, 255, 255, 0.14)",
  text: "#f2f2f7",
  muted: "rgba(235, 235, 245, 0.62)",
  badgeBg: "rgba(255, 255, 255, 0.12)",
  badgeText: "rgba(235, 235, 245, 0.78)",
  selectedBg: "rgba(10, 132, 255, 0.38)",
  inputBg: "rgba(255, 255, 255, 0.08)",
  inputBorder: "rgba(255, 255, 255, 0.16)",
  inputPlaceholder: "rgba(235, 235, 245, 0.5)",
};
