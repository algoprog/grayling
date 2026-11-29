| program | grey text | Tab takes it once | a typo | password | cursor |
|---|---|---|---|---|---|
| GTK 3 (3.24) | shows [tions about] | yes | word sent; Tab puts it right | shows nothing, Tab not taken (purpose password sent: 0) | right: x 40 → 95, y 47 in a window of 360×100 |
| GTK 4 | shows [tions about] | yes | word sent; Tab puts it right | shows nothing, Tab not taken (purpose password sent: 1) | right: x 30 → 95, y 47 in a window of 420×100 |
| Qt 5 (PyQt5) | shows [tions about] | yes | word sent; Tab puts it right | shows nothing, Tab not taken (purpose password sent: 0) | right: x 4 → 68, y 4 in a window of 420×100 |
| Qt 6 (PyQt6) | shows [tions about] | yes | word sent; Tab puts it right | shows nothing, Tab not taken (purpose password sent: 0) | right: x 4 → 63, y 4 in a window of 420×100 |
| Firefox | shows [tions about] | yes | word sent; Tab puts it right | shows nothing, Tab not taken (purpose password sent: 1; keys that reached the engine: 10) | right: x 43 → 136, y 26 in a window of 1280×800 |
| Google Chrome (X11) | shows [tions about] | yes | no fix offered (the program tells no text), the word and Tab left alone | shows nothing, Tab not taken (purpose password sent: 0; keys that reached the engine: 0) | right: x 31 → 134, y 172 in a window of 1050×780 |
| Electron (npm electron, Chromium inside) | shows [tions about] | yes | no fix offered (the program tells no text), the word and Tab left alone | shows nothing, Tab not taken (purpose password sent: 0; keys that reached the engine: 0) | right: x 27 → 130, y 29 in a window of 1000×700 |
| LibreOffice Writer (GTK 3 plugin) | shows | yes | no fix offered (Writer deletes one character too many); suggestions stay | no password field in the program | right: x 282 → 351, y 247 in a window of 1280×779 |
| LibreOffice Writer (X11 plugin, XIM) | sent, not seen (diff 0) | no: [Hello ques] | no fix offered (the program tells no text), the word and Tab left alone | no password field in the program | right: x 288 → 348, y 244 in a window of 1280×779 |
| Mousepad (Xfce, GTK 3) | shows | yes | word sent; Tab puts it right | no password field in the program | right: x 13 → 94, y 52 in a window of 640×480 |
| gedit (GTK 3) | shows | yes | word sent; Tab puts it right | no password field in the program | right: x 40 → 121, y 51 in a window of 910×756 |
