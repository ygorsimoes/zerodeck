export const REPO_URL = 'https://github.com/ygorsimoes/zerodeck.git';
export const DEV_SCRIPT_URL = 'https://github.com/ygorsimoes/zerodeck/blob/main/scripts/dev.sh';

export const BUILD_FROM_MAIN_COMMAND = [
  `git clone ${REPO_URL}`,
  'cd zerodeck',
  './scripts/dev.sh',
].join('\n');
