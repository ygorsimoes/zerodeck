export const REPO_URL = 'https://github.com/ygorsimoes/zerodeck.git';
export const DEV_RUN_URL = 'https://github.com/ygorsimoes/zerodeck/blob/main/scripts/dev-run.sh';

export const BUILD_FROM_MAIN_COMMAND = [
  `git clone ${REPO_URL}`,
  'cd zerodeck',
  './scripts/dev-run.sh',
].join('\n');
