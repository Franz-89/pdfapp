# The included fonts

Liberation Sans, Serif and Mono **2.1.5** (30 September 2021), in four styles each. They are as wide as
Arial, Times New Roman and Courier New, and write Latin, Greek and Cyrillic. They have no Arabic,
Chinese, Japanese, Korean or emoji. They have the letters of Hebrew, but the app does not write from
right to left yet, so it refuses them. In Serif and Mono, a second accent on a letter that already has a
dot below, as in the ẹ́ of Yoruba, is drawn too far to the right: the fonts do not say where it goes.

- **Origin:** `liberation-fonts-ttf-2.1.5.tar.gz`, linked by the
  [release 2.1.5](https://github.com/liberationfonts/liberation-fonts/releases/tag/2.1.5) of the
  project, SHA-256 `7191c669bf38899f73a2094ed00f7b800553364f90e2637010a69c0e268f25d0`.
- **License:** SIL Open Font License 1.1, in [LICENSE](LICENSE), as it is in the archive. It covers
  these files, not the program nor the PDFs made with it. Every package that contains the fonts
  carries this text.
- **Do not change the files:** a changed font could not keep the name Liberation. A test compares them
  with the list below.
- **How they are used:** they are inside the programs that write text, and the system reads from the
  disk only the parts that are used, when they are used. The packages for the Mac have the same
  programs for two processors, so the fonts are once in a folder beside them (`fonts`, or
  `Resources/Fonts` in the app), with this license. A program built with `PDFAPP_FONTS_BESIDE=1` looks
  for them there, or first in `PDFAPP_FONTS_DIR`: it reads a font when it is needed, and refuses to
  write if the file is missing or is not the one it knows by size and sum (`src/font_files.rs`).

To update them, replace the files with those of a new release, and the version and the checksums here
and in `src/font_files.rs`: the tests tell which are wrong.
Look at the pictures of the tests again: `PDFAPP_PAGE_PICTURES=<folder> cargo test -p pdfapp-page`.
Texts already saved in a list of edits may wrap in other places if a width has changed.

```
bd62a0672d0b9b6710b01df434c80ad54fa5f0835207eb7b17b7a761463067bb  LiberationMono-Bold.ttf
79451f3c09fe25116098853b7a2ca6e2436220ccc11af022979adbcf195be130  LiberationMono-BoldItalic.ttf
605c01c711b44480a7508d349dfbf3264e81fa43d69e61cfa7d10b86e764c4d1  LiberationMono-Italic.ttf
f2b83c763e8afd21709333370bed4774337fae82267937e2b5aea7e2fbd922c1  LiberationMono-Regular.ttf
788abee4c806d660e8aee46689dd8540cd4bb98da03dcc9d171ce3efd99a9173  LiberationSans-Bold.ttf
698da70fc191cc5f33ad4d6d3fe830fe4624b898ea2e3169955928b7c491f1ee  LiberationSans-BoldItalic.ttf
e5bae5c4cde31f22142753855f4f8fb86da6ff39955ed3c0a11248b0d16948b0  LiberationSans-Italic.ttf
76d04c18ea243f426b7de1f3ad208e927008f961dc5945e5aad352d0dfde8ee8  LiberationSans-Regular.ttf
d754ba427cfe0bca54ae052384baa8f842da5bd6550ad4da024ac441e7a7d5ce  LiberationSerif-Bold.ttf
f17db8af71e24d2066b587546021d4f0b296be389512b658dec3c09affeb11a7  LiberationSerif-BoldItalic.ttf
0e3dea9f8d613e006ccfa62201f33e265d19167bd0907725c3e145368b04fc2e  LiberationSerif-Italic.ttf
058ea80864aef09a23f45cbec2bb5400bc3dfbdea01c3f10538a21fcb497fb74  LiberationSerif-Regular.ttf
93fed46019c38bbe566b479d22148e2e8a1e85ada614accb0211c37b2c61c19b  LICENSE
b627404917ef824675cb24c32e2facd0b57650627955f3fc3d8a8863c5d0adfc  AUTHORS
```
