# Bundled fonts

Poppins Regular, Medium, Bold and their italics (`Poppins-*.ttf`), TrueType outlines (`glyf`), 1000 units per em.

- License: SIL Open Font License 1.1, see `OFL.txt`.
- Copyright line, read from the `name` table (ID 0) of every file: `Copyright 2020 The Poppins Project Authors (https://github.com/itfoundry/Poppins)`.
- Source of the binaries: copied unmodified from the Google Fonts collection of the machine that built this crate (`Poppins-{Regular,Medium,Bold,Italic,MediumItalic,BoldItalic}.ttf`). They were not downloaded from the upstream repository, so compare them with a release of https://github.com/itfoundry/Poppins before shipping an app.
- `OFL.txt` was assembled from the standard OFL 1.1 text (taken from another Google Fonts family on the same machine) with the first line replaced by the Poppins copyright line above. Compared with the upstream repository's `OFL.txt` it differs only in the copyright line, one license URL and whitespace. The binaries themselves could not be compared (no matching upstream file was found), so replace both with the upstream release files when you verify them.

## Why Poppins

The document model defaults to the Roblox font `Gotham`, which is not freely redistributable. Poppins is a geometric sans with similar proportions and is used as an explicit stand-in: a preview rendered with it is not pixel-identical to Roblox. Other families (`Montserrat`, `Inter`, ...) are not bundled yet; unknown families fall back to Poppins and the renderer reports a warning once per family.

The files are only embedded when the default cargo feature `bundled-fonts` is on.
