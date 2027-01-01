import js from '@eslint/js';
import globals from 'globals';
import tseslint from 'typescript-eslint';
import hooks from 'eslint-plugin-react-hooks';

export default [
  { ignores: ['web/generated/**'] },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  { files: ['web/**/*.{js,ts,tsx}'], languageOptions: { globals: globals.browser } },
  { files: ['web/**/*.tsx'], rules: {
    'react-hooks/rules-of-hooks': 'error',
    'react-hooks/exhaustive-deps': 'error',
  }, plugins: { 'react-hooks': hooks } },
  { files: ['web/media-worker.js'], languageOptions: { globals: globals.serviceworker } },
  { files: ['tests/ui/**', 'scripts/*.mjs', 'codegen.mjs', '*.config.js'], languageOptions: { globals: { ...globals.node, ...globals.browser } } },
];
