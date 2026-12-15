import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';

import App from './App';
import { installTranslator } from './i18n';
import { initialTheme } from './lib/theme';
import '@fontsource/neucha/400.css';
import '@fontsource/caveat/500.css';
import '@fontsource/jetbrains-mono/500.css';
import './styles.css';

document.documentElement.dataset.theme = initialTheme();

const container = document.getElementById('root');
if (!container) throw new Error('#root is missing from index.html');

createRoot(container).render(
  <StrictMode>
    <App />
  </StrictMode>,
);

installTranslator();
