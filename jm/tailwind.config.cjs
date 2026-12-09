module.exports = {
  content: ["./index.html", "./src/**/*.{js,ts,jsx,tsx}"],
  theme: {
    extend: {
      colors: Object.fromEntries([
        "canvas", "panel", "subtle", "pressed", "ink", "ink-strong", "ink-secondary",
        "ink-muted", "ink-subtle", "ink-faint", "line", "line-soft", "line-strong", "line-focus",
        "control", "control-hover", "control-active", "on-control", "danger", "danger-soft",
        "danger-hover", "danger-line", "success", "success-line", "warning", "warning-soft",
        "warning-line", "link", "link-hover",
      ].map(name => [name, `rgb(var(--app-${name}) / <alpha-value>)`])),
    },
  },
  plugins: [],
};
