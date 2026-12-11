// static/styles.css is read as text by src/contrast.test.ts; Vitest skips CSS otherwise.
export default { test: { css: { include: [/styles\.css/] } } };
