//! Correspondance de modèle par corrélation croisée normalisée (NCC).
//!
//! La NCC ne dépend ni de la luminosité ni du contraste : un bandeau un peu plus sombre
//! (gamma, HDR, filtre de la carte graphique) est reconnu pareil.

/// Image en niveaux de gris, ligne par ligne.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrayImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl GrayImage {
    /// Lit une image PGM binaire (`P5`, 8 bits). Format choisi car trivial à produire
    /// depuis n'importe quel éditeur d'image et sans dépendance.
    ///
    /// # Errors
    /// Format non pris en charge ou fichier tronqué.
    pub fn from_pgm(bytes: &[u8]) -> Result<Self, String> {
        let mut fields = Vec::new();
        let mut i = 0;
        while fields.len() < 4 {
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b'#' {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            let start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if start == i {
                return Err("en-tête PGM incomplet".into());
            }
            fields.push(
                std::str::from_utf8(&bytes[start..i])
                    .map_err(|e| e.to_string())?
                    .to_string(),
            );
        }
        if fields[0] != "P5" {
            return Err("seul le PGM binaire (P5) est pris en charge".into());
        }
        let parse = |s: &str| s.parse::<u32>().map_err(|e| format!("en-tête PGM : {e}"));
        let (width, height, max) = (parse(&fields[1])?, parse(&fields[2])?, parse(&fields[3])?);
        if max > 255 {
            return Err("seul le PGM 8 bits est pris en charge".into());
        }
        let data = &bytes[(i + 1).min(bytes.len())..];
        let n = (width * height) as usize;
        if data.len() < n {
            return Err("données PGM tronquées".into());
        }
        Ok(Self {
            width,
            height,
            pixels: data[..n].to_vec(),
        })
    }
}

/// Modèle pré-calculé (moyenne et norme), réutilisé à chaque image.
#[derive(Debug, Clone)]
pub struct TemplateMatcher {
    template: GrayImage,
    centered: Vec<f32>,
    norm: f32,
}

impl TemplateMatcher {
    #[must_use]
    pub fn new(template: GrayImage) -> Self {
        let n = template.pixels.len().max(1) as f32;
        let mean = template.pixels.iter().map(|&p| f32::from(p)).sum::<f32>() / n;
        let centered: Vec<f32> = template
            .pixels
            .iter()
            .map(|&p| f32::from(p) - mean)
            .collect();
        let norm = centered.iter().map(|v| v * v).sum::<f32>().sqrt();
        Self {
            template,
            centered,
            norm,
        }
    }

    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.template.width, self.template.height)
    }

    /// Meilleur score dans `[-1, 1]` en faisant glisser le modèle sur la zone.
    /// La zone doit être au moins aussi grande que le modèle (sinon score −1).
    #[must_use]
    pub fn best_score(&self, region: &GrayImage) -> f32 {
        let (tw, th) = (self.template.width as usize, self.template.height as usize);
        let (rw, rh) = (region.width as usize, region.height as usize);
        if tw == 0
            || th == 0
            || rw < tw
            || rh < th
            || region.pixels.len() < rw * rh
            || self.norm == 0.0
        {
            return -1.0;
        }
        let n = (tw * th) as f32;
        let mut best = -1.0_f32;
        for oy in 0..=(rh - th) {
            for ox in 0..=(rw - tw) {
                let mut sum = 0.0_f32;
                for y in 0..th {
                    let row = &region.pixels[(oy + y) * rw + ox..(oy + y) * rw + ox + tw];
                    sum += row.iter().map(|&p| f32::from(p)).sum::<f32>();
                }
                let mean = sum / n;
                let (mut dot, mut sq) = (0.0_f32, 0.0_f32);
                for y in 0..th {
                    let row = &region.pixels[(oy + y) * rw + ox..(oy + y) * rw + ox + tw];
                    let trow = &self.centered[y * tw..(y + 1) * tw];
                    for (&p, &t) in row.iter().zip(trow) {
                        let c = f32::from(p) - mean;
                        dot += c * t;
                        sq += c * c;
                    }
                }
                if sq > 0.0 {
                    best = best.max(dot / (sq.sqrt() * self.norm));
                }
            }
        }
        best
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use super::*;

    /// Motif de test : un « X » clair sur fond sombre.
    pub(crate) fn cross(size: u32, fg: u8, bg: u8) -> GrayImage {
        let mut pixels = vec![bg; (size * size) as usize];
        for i in 0..size {
            pixels[(i * size + i) as usize] = fg;
            pixels[(i * size + (size - 1 - i)) as usize] = fg;
        }
        GrayImage {
            width: size,
            height: size,
            pixels,
        }
    }

    pub(crate) fn embed(inner: &GrayImage, w: u32, h: u32, x: u32, y: u32, bg: u8) -> GrayImage {
        let mut pixels = vec![bg; (w * h) as usize];
        for row in 0..inner.height {
            for col in 0..inner.width {
                pixels[((y + row) * w + x + col) as usize] =
                    inner.pixels[(row * inner.width + col) as usize];
            }
        }
        GrayImage {
            width: w,
            height: h,
            pixels,
        }
    }

    #[test]
    fn finds_template_anywhere_and_ignores_brightness() {
        let m = TemplateMatcher::new(cross(12, 240, 20));
        // Même motif, plus sombre et moins contrasté, décalé dans une zone plus grande.
        let region = embed(&cross(12, 150, 60), 40, 20, 17, 5, 60);
        assert!(m.best_score(&region) > 0.99);
    }

    #[test]
    fn rejects_other_content() {
        let m = TemplateMatcher::new(cross(12, 240, 20));
        let mut noise = GrayImage {
            width: 30,
            height: 20,
            pixels: vec![0; 600],
        };
        for (i, p) in noise.pixels.iter_mut().enumerate() {
            *p = u8::try_from((i * 37 + i / 7) % 251).unwrap();
        }
        assert!(m.best_score(&noise) < 0.6);
    }

    #[test]
    fn parses_pgm() {
        let mut file = b"P5\n# commentaire\n2 2\n255\n".to_vec();
        file.extend_from_slice(&[0, 64, 128, 255]);
        let img = GrayImage::from_pgm(&file).unwrap();
        assert_eq!((img.width, img.height), (2, 2));
        assert_eq!(img.pixels, [0, 64, 128, 255]);
    }
}
