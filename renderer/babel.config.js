module.exports = {
  presets: [
    [
      'next/babel',
      {
        'preset-env': {
          targets: {
            // The page runs in WebView2; 109 is its last one for Windows 7/8.
            chrome: '109',
          },
        },
      },
    ],
  ],
}
