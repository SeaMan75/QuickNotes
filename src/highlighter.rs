use eframe::egui::{Color32, FontId, TextFormat, text::LayoutJob};
use syntect::easy::HighlightLines;
use syntect::highlighting::{Style, Theme, ThemeSet};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

pub struct MarkdownHighlighter {
    ps: SyntaxSet,
    theme: Theme,
}

impl Default for MarkdownHighlighter {
    fn default() -> Self {
        let ps = SyntaxSet::load_defaults_newlines();
        let ts = ThemeSet::load_defaults();
        let theme = ts
            .themes
            .get("base16-ocean.dark")
            .cloned()
            .unwrap_or_else(|| ts.themes.values().next().unwrap().clone());
        Self { ps, theme }
    }
}

impl MarkdownHighlighter {
    pub fn highlight(&self, text: &str, font_size: f32) -> LayoutJob {
        let mut job = LayoutJob::default();

        let base_format = TextFormat {
            font_id: FontId::proportional(font_size),
            color: Color32::from_rgb(220, 225, 232),
            ..Default::default()
        };

        let inline_code_format = TextFormat {
            font_id: FontId::monospace((font_size - 0.5).max(10.0)),
            color: Color32::from_rgb(245, 195, 120),
            background: Color32::from_rgb(48, 53, 64),
            ..Default::default()
        };

        let fence_format = TextFormat {
            font_id: FontId::monospace((font_size - 1.0).max(10.0)),
            color: Color32::from_rgb(120, 130, 145),
            background: Color32::from_rgb(28, 31, 36),
            ..Default::default()
        };

        let code_font = FontId::monospace((font_size - 1.0).max(10.0));
        let code_bg = Color32::from_rgb(28, 31, 36);

        let mut in_code_block = false;
        let mut highlighter: Option<HighlightLines<'_>> = None;

        for line in LinesWithEndings::from(text) {
            let trimmed = line.trim_start();
            if trimmed.starts_with("```") {
                in_code_block = !in_code_block;
                if in_code_block {
                    let lang = trimmed.trim_start_matches('`').trim();
                    let syntax = if lang.is_empty() {
                        self.ps.find_syntax_plain_text()
                    } else {
                        self.ps
                            .find_syntax_by_token(lang)
                            .unwrap_or_else(|| self.ps.find_syntax_plain_text())
                    };
                    highlighter = Some(HighlightLines::new(syntax, &self.theme));
                } else {
                    highlighter = None;
                }
                job.append(line, 0.0, fence_format.clone());
                continue;
            }

            if in_code_block {
                if let Some(ref mut hl) = highlighter {
                    if let Ok(ranges) = hl.highlight_line(line, &self.ps) {
                        for (style, fragment) in ranges {
                            job.append(
                                fragment,
                                0.0,
                                syntect_to_text_format(style, code_font.clone(), code_bg),
                            );
                        }
                        continue;
                    }
                }
                job.append(
                    line,
                    0.0,
                    TextFormat {
                        font_id: code_font.clone(),
                        color: Color32::from_rgb(165, 224, 155),
                        background: code_bg,
                        ..Default::default()
                    },
                );
                continue;
            }

            if trimmed.starts_with('#') {
                let hashes = trimmed.chars().take_while(|&c| c == '#').count();
                if hashes <= 6 && trimmed.chars().nth(hashes) == Some(' ') {
                    let h_size = match hashes {
                        1 => font_size + 6.0,
                        2 => font_size + 4.0,
                        3 => font_size + 2.0,
                        _ => font_size + 1.0,
                    };
                    let header_fmt = TextFormat {
                        font_id: FontId::proportional(h_size),
                        color: Color32::from_rgb(125, 190, 255),
                        ..Default::default()
                    };
                    job.append(line, 0.0, header_fmt);
                    continue;
                }
            }

            self.highlight_inline(line, &mut job, &base_format, &inline_code_format, font_size);
        }

        job
    }

    fn highlight_inline(
        &self,
        line: &str,
        job: &mut LayoutJob,
        base_format: &TextFormat,
        inline_code_format: &TextFormat,
        font_size: f32,
    ) {
        let bold_format = TextFormat {
            font_id: FontId::proportional(font_size),
            color: Color32::from_rgb(255, 215, 140),
            ..Default::default()
        };

        let italic_format = TextFormat {
            font_id: FontId::proportional(font_size),
            color: Color32::from_rgb(185, 215, 245),
            italics: true,
            ..Default::default()
        };

        let mut rest = line;
        while !rest.is_empty() {
            let next_tick = rest.find('`');
            let next_star = rest.find('*');

            let next_pos = match (next_tick, next_star) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (Some(a), None) => Some(a),
                (None, Some(b)) => Some(b),
                (None, None) => None,
            };

            let Some(pos) = next_pos else {
                job.append(rest, 0.0, base_format.clone());
                break;
            };

            if pos > 0 {
                job.append(&rest[..pos], 0.0, base_format.clone());
                rest = &rest[pos..];
            }

            if rest.starts_with('`') && !rest.starts_with("```") {
                if let Some(end) = rest[1..].find('`') {
                    let span_end = 1 + end + 1;
                    let code_span = &rest[..span_end];
                    if !code_span.contains('\n') && end > 0 {
                        job.append(code_span, 0.0, inline_code_format.clone());
                        rest = &rest[span_end..];
                        continue;
                    }
                }
                job.append("`", 0.0, base_format.clone());
                rest = &rest[1..];
            } else if rest.starts_with("**") {
                if let Some(end) = rest[2..].find("**") {
                    let span_end = 2 + end + 2;
                    let bold_span = &rest[..span_end];
                    if !bold_span.contains('\n') {
                        job.append(bold_span, 0.0, bold_format.clone());
                        rest = &rest[span_end..];
                        continue;
                    }
                }
                job.append("**", 0.0, base_format.clone());
                rest = &rest[2..];
            } else if rest.starts_with('*') {
                if let Some(end) = rest[1..].find('*') {
                    let span_end = 1 + end + 1;
                    let italic_span = &rest[..span_end];
                    if !italic_span.contains('\n') && end > 0 {
                        job.append(italic_span, 0.0, italic_format.clone());
                        rest = &rest[span_end..];
                        continue;
                    }
                }
                job.append("*", 0.0, base_format.clone());
                rest = &rest[1..];
            } else {
                let ch_len = rest.chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                job.append(&rest[..ch_len], 0.0, base_format.clone());
                rest = &rest[ch_len..];
            }
        }
    }
}

fn syntect_to_text_format(style: Style, font_id: FontId, bg: Color32) -> TextFormat {
    let fg = Color32::from_rgb(style.foreground.r, style.foreground.g, style.foreground.b);
    TextFormat {
        font_id,
        color: fg,
        background: bg,
        italics: style
            .font_style
            .contains(syntect::highlighting::FontStyle::ITALIC),
        underline: if style
            .font_style
            .contains(syntect::highlighting::FontStyle::UNDERLINE)
        {
            eframe::egui::Stroke::new(1.0_f32, fg)
        } else {
            eframe::egui::Stroke::NONE
        },
        ..Default::default()
    }
}
