/** @type {import('tailwindcss').Config} */
export default {
  darkMode: 'class',
  content: ['./index.html', './src/**/*.{vue,js,ts,jsx,tsx}'],
  theme: {
    extend: {
      colors: {
        ds: {
          sidebar: 'var(--bg-sidebar)',
          canvas: 'var(--bg-canvas)',
          surface: 'var(--bg-surface)',
          hover: 'var(--bg-surface-hover)',
          inset: 'var(--bg-inset)',
          hairline: 'var(--border-hairline)',
          subtle: 'var(--border-subtle)',
          primary: 'var(--text-primary)',
          secondary: 'var(--text-secondary)',
          muted: 'var(--text-muted)',
          accent: 'var(--accent)',
          'accent-hover': 'var(--accent-hover)',
        },
      },
    },
  },
  plugins: [],
}
