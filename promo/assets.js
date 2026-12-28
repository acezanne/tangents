const PROMO = {
  "tiles": [
    {
      "id": "shapes",
      "title": "shapes that play",
      "text": "draw lines, curves and waves on the canvas and hear them as notes",
      "alt": "drawn curves in note colours on the canvas, their points showing",
      "shots": [{ "src": "../site/shots/canvas.jpg", "crop": [1100, 150, 900, 1018] }]
    },
    {
      "id": "chords",
      "title": "chords and scales",
      "text": "a chord row for the key you are in, and a sheet with all the others",
      "alt": "the chord sheet's coloured table above the chord row with G chosen",
      "shots": [
        { "src": "../site/shots/chords.jpg", "crop": [197, 88, 590, 325] },
        { "src": "../site/shots/chords.jpg", "crop": [76, 554, 530, 297] }
      ]
    },
    {
      "id": "capture",
      "title": "capture and loop",
      "text": "the last ten minutes of playing are kept: pick a section and use it",
      "alt": "lanes that keep chords, controls and notes, above a recorded take with a loop picked from it",
      "shots": [
        { "src": "shots/capture-lanes.png", "crop": [790, 0, 760, 456] },
        { "src": "../site/shots/interface.jpg", "crop": [396, 771, 860, 479] }
      ]
    },
    {
      "id": "devices",
      "title": "the tg- devices",
      "text": "instruments and effects of its own, such as the guitar amp tg-stack",
      "alt": "tg-stack, an amp: its danger zone warning, volume and tone pads, speakers and room feedback",
      "shots": [{ "src": "../site/shots/instruments.jpg", "crop": [0, 0, 890, 1007] }]
    },
    {
      "id": "piano-room",
      "title": "piano room",
      "text": "a separate room with an upright piano, for playing without a project",
      "alt": "an upright piano drawn in white lines on a dark floor, two candles and a metronome beside it",
      "shots": [{ "src": "../site/shots/piano-room.jpg", "crop": [600, 0, 1105, 1250] }]
    }
  ],
  "assets": [
    { "name": "hero", "page": "hero.html", "size": [1600, 560], "out": "docs/readme/hero.jpg", "about": "the readme's head: wordmark, wave line, quote" },
    { "name": "tile: shapes", "page": "tile.html?id=shapes", "size": [288, 360], "out": "docs/readme/tile-shapes.png", "about": "readme highlight 1" },
    { "name": "tile: chords", "page": "tile.html?id=chords", "size": [288, 360], "out": "docs/readme/tile-chords.png", "about": "readme highlight 2" },
    { "name": "tile: capture", "page": "tile.html?id=capture", "size": [288, 360], "out": "docs/readme/tile-capture.png", "about": "readme highlight 3" },
    { "name": "tile: devices", "page": "tile.html?id=devices", "size": [288, 360], "out": "docs/readme/tile-devices.png", "about": "readme highlight 4" },
    { "name": "tile: piano room", "page": "tile.html?id=piano-room", "size": [288, 360], "out": "docs/readme/tile-piano-room.png", "about": "readme highlight 5" }
  ]
};
