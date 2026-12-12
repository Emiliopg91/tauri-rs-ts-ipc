//! The `#[serde(...)]` attributes that change the JSON a type is written as or read from

use syn::{Attribute, LitStr, meta::ParseNestedMeta};

/// Which way a type crosses the IPC boundary
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Only sent by the frontend: deserialized
    In,
    /// Only received by the frontend: serialized
    Out,
    Both,
}

impl Direction {
    pub fn from_uses(input: bool, output: bool) -> Self {
        match (input, output) {
            (true, false) => Direction::In,
            (false, true) => Direction::Out,
            _ => Direction::Both,
        }
    }

    pub fn reads(self) -> bool {
        self != Direction::In
    }

    pub fn writes(self) -> bool {
        self != Direction::Out
    }
}

/// A `rename_all` rule
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenameRule {
    Lower,
    Upper,
    Pascal,
    Camel,
    Snake,
    ScreamingSnake,
    Kebab,
    ScreamingKebab,
}

impl RenameRule {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "lowercase" => RenameRule::Lower,
            "UPPERCASE" => RenameRule::Upper,
            "PascalCase" => RenameRule::Pascal,
            "camelCase" => RenameRule::Camel,
            "snake_case" => RenameRule::Snake,
            "SCREAMING_SNAKE_CASE" => RenameRule::ScreamingSnake,
            "kebab-case" => RenameRule::Kebab,
            "SCREAMING-KEBAB-CASE" => RenameRule::ScreamingKebab,
            _ => return None,
        })
    }

    /// Applies the rule to a field name, written in snake_case, as serde does
    pub fn apply_to_field(self, field: &str) -> String {
        match self {
            RenameRule::Lower | RenameRule::Snake => field.to_string(),
            RenameRule::Upper | RenameRule::ScreamingSnake => field.to_ascii_uppercase(),
            RenameRule::Pascal => {
                let mut pascal = String::new();
                let mut capitalize = true;
                for ch in field.chars() {
                    if ch == '_' {
                        capitalize = true;
                    } else if capitalize {
                        pascal.push(ch.to_ascii_uppercase());
                        capitalize = false;
                    } else {
                        pascal.push(ch);
                    }
                }
                pascal
            }
            RenameRule::Camel => {
                let pascal = RenameRule::Pascal.apply_to_field(field);
                let mut chars = pascal.chars();
                chars
                    .next()
                    .map(|c| c.to_ascii_lowercase().to_string() + chars.as_str())
                    .unwrap_or_default()
            }
            RenameRule::Kebab => field.replace('_', "-"),
            RenameRule::ScreamingKebab => field.to_ascii_uppercase().replace('_', "-"),
        }
    }

    /// Applies the rule to a variant name, written in PascalCase, as serde does
    pub fn apply_to_variant(self, variant: &str) -> String {
        match self {
            RenameRule::Pascal => variant.to_string(),
            RenameRule::Lower => variant.to_ascii_lowercase(),
            RenameRule::Upper => variant.to_ascii_uppercase(),
            RenameRule::Camel => {
                let mut chars = variant.chars();
                chars
                    .next()
                    .map(|c| c.to_ascii_lowercase().to_string() + chars.as_str())
                    .unwrap_or_default()
            }
            RenameRule::Snake => {
                let mut snake = String::new();
                for (i, ch) in variant.char_indices() {
                    if i > 0 && ch.is_uppercase() {
                        snake.push('_');
                    }
                    snake.push(ch.to_ascii_lowercase());
                }
                snake
            }
            RenameRule::ScreamingSnake => RenameRule::Snake
                .apply_to_variant(variant)
                .to_ascii_uppercase(),
            RenameRule::Kebab => RenameRule::Snake
                .apply_to_variant(variant)
                .replace('_', "-"),
            RenameRule::ScreamingKebab => RenameRule::ScreamingSnake
                .apply_to_variant(variant)
                .replace('_', "-"),
        }
    }
}

/// A value given for both ways (`rename = "x"`) or for each (`rename(serialize = "x")`)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair<T> {
    pub ser: Option<T>,
    pub de: Option<T>,
}

impl<T> Default for Pair<T> {
    fn default() -> Self {
        Pair {
            ser: None,
            de: None,
        }
    }
}

impl<T: Clone + PartialEq> Pair<T> {
    /// The value for a direction: when it differs between both ways, the one the frontend reads
    pub fn get(&self, dir: Direction) -> Option<T> {
        match dir {
            Direction::In => self.de.clone(),
            Direction::Out | Direction::Both => self.ser.clone(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ContainerAttrs {
    pub rename_all: Pair<RenameRule>,
    pub tag: Option<String>,
    pub content: Option<String>,
    pub untagged: bool,
    pub transparent: bool,
    /// Every field takes its default value when missing
    pub default: bool,
}

#[derive(Debug, Clone, Default)]
pub struct FieldAttrs {
    pub rename: Pair<String>,
    pub skip_serializing: bool,
    pub skip_deserializing: bool,
    pub skip_serializing_if: bool,
    pub default: bool,
    pub flatten: bool,
}

#[derive(Debug, Clone, Default)]
pub struct VariantAttrs {
    pub rename: Pair<String>,
    /// For the fields of a struct variant
    pub rename_all: Pair<RenameRule>,
    pub skip_serializing: bool,
    pub skip_deserializing: bool,
    pub untagged: bool,
}

/// How a field appears in the JSON of a direction
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Required,
    Optional,
    Omitted,
}

impl FieldAttrs {
    pub fn parse(attrs: &[Attribute]) -> Self {
        let mut res = FieldAttrs::default();
        for_each_serde_meta(attrs, |meta| {
            let key = meta_key(&meta);
            match key.as_str() {
                "rename" => res.rename = parse_pair(&meta, |s| Some(s.to_string()))?,
                "skip" => {
                    res.skip_serializing = true;
                    res.skip_deserializing = true;
                }
                "skip_serializing" => res.skip_serializing = true,
                "skip_deserializing" => res.skip_deserializing = true,
                "skip_serializing_if" => {
                    res.skip_serializing_if = true;
                    skip_value(&meta)?;
                }
                "default" => {
                    res.default = true;
                    skip_value(&meta)?;
                }
                "flatten" => res.flatten = true,
                _ => skip_value(&meta)?,
            }
            Ok(())
        });
        res
    }

    /// Whether the field is in the JSON of a direction, given whether its container gives every
    /// field a default value
    pub fn presence(&self, dir: Direction, container_default: bool) -> Presence {
        let default = self.default || container_default;
        match dir {
            Direction::Out if self.skip_serializing => Presence::Omitted,
            Direction::Out if self.skip_serializing_if => Presence::Optional,
            Direction::In if self.skip_deserializing => Presence::Omitted,
            Direction::In if default => Presence::Optional,
            Direction::Both if self.skip_serializing && self.skip_deserializing => {
                Presence::Omitted
            }
            Direction::Both if self.skip_serializing || self.skip_serializing_if => {
                Presence::Optional
            }
            _ => Presence::Required,
        }
    }
}

impl ContainerAttrs {
    pub fn parse(attrs: &[Attribute]) -> Self {
        let mut res = ContainerAttrs::default();
        for_each_serde_meta(attrs, |meta| {
            match meta_key(&meta).as_str() {
                "rename_all" => res.rename_all = parse_pair(&meta, RenameRule::parse)?,
                "tag" => res.tag = Some(meta.value()?.parse::<LitStr>()?.value()),
                "content" => res.content = Some(meta.value()?.parse::<LitStr>()?.value()),
                "untagged" => res.untagged = true,
                "transparent" => res.transparent = true,
                "default" => {
                    res.default = true;
                    skip_value(&meta)?;
                }
                _ => skip_value(&meta)?,
            }
            Ok(())
        });
        res
    }
}

impl VariantAttrs {
    pub fn parse(attrs: &[Attribute]) -> Self {
        let mut res = VariantAttrs::default();
        for_each_serde_meta(attrs, |meta| {
            match meta_key(&meta).as_str() {
                "rename" => res.rename = parse_pair(&meta, |s| Some(s.to_string()))?,
                "rename_all" => res.rename_all = parse_pair(&meta, RenameRule::parse)?,
                "skip" => {
                    res.skip_serializing = true;
                    res.skip_deserializing = true;
                }
                "skip_serializing" => res.skip_serializing = true,
                "skip_deserializing" => res.skip_deserializing = true,
                "untagged" => res.untagged = true,
                _ => skip_value(&meta)?,
            }
            Ok(())
        });
        res
    }

    /// Whether the variant can be in the JSON of a direction
    pub fn present(&self, dir: Direction) -> bool {
        match dir {
            Direction::Out => !self.skip_serializing,
            Direction::In => !self.skip_deserializing,
            Direction::Both => !(self.skip_serializing && self.skip_deserializing),
        }
    }
}

/// The name a field or variant has in the JSON of a direction
pub fn json_name(
    ident: &str,
    rename: &Pair<String>,
    rule: &Pair<RenameRule>,
    dir: Direction,
    variant: bool,
) -> String {
    rename.get(dir).unwrap_or_else(|| match rule.get(dir) {
        Some(rule) if variant => rule.apply_to_variant(ident),
        Some(rule) => rule.apply_to_field(ident),
        None => ident.to_string(),
    })
}

/// The `rename_all` of `#[tauri::command(rename_all = "...")]`: the case of the argument names
/// the frontend sends, camelCase by default
pub fn command_rename_rule(attrs: &[Attribute]) -> RenameRule {
    let mut rule = RenameRule::Camel;
    for attr in attrs {
        let path = attr.path();
        if path.segments.len() == 2
            && path.segments[0].ident == "tauri"
            && path.segments[1].ident == "command"
            && matches!(attr.meta, syn::Meta::List(_))
        {
            let _ = attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("rename_all") {
                    if let Some(r) = RenameRule::parse(&meta.value()?.parse::<LitStr>()?.value()) {
                        rule = r;
                    }
                } else {
                    skip_value(&meta)?;
                }
                Ok(())
            });
        }
    }
    rule
}

fn for_each_serde_meta(attrs: &[Attribute], mut f: impl FnMut(ParseNestedMeta) -> syn::Result<()>) {
    for attr in attrs.iter().filter(|a| a.path().is_ident("serde")) {
        // An attribute serde itself would reject is left to the compiler to report
        let _ = attr.parse_nested_meta(&mut f);
    }
}

fn meta_key(meta: &ParseNestedMeta) -> String {
    meta.path
        .get_ident()
        .map(ToString::to_string)
        .unwrap_or_default()
}

/// Consumes the value of an attribute not handled: `= expr` or `(...)`
fn skip_value(meta: &ParseNestedMeta) -> syn::Result<()> {
    if meta.input.peek(syn::Token![=]) {
        meta.value()?.parse::<syn::Expr>()?;
    } else if meta.input.peek(syn::token::Paren) {
        meta.parse_nested_meta(|inner| skip_value(&inner))?;
    }
    Ok(())
}

/// `key = "value"` or `key(serialize = "value", deserialize = "value")`
fn parse_pair<T>(
    meta: &ParseNestedMeta,
    parse: impl Fn(&str) -> Option<T>,
) -> syn::Result<Pair<T>> {
    let mut pair = Pair {
        ser: None,
        de: None,
    };
    if meta.input.peek(syn::Token![=]) {
        let value = meta.value()?.parse::<LitStr>()?.value();
        pair.ser = parse(&value);
        pair.de = parse(&value);
    } else {
        meta.parse_nested_meta(|inner| {
            let value = inner.value()?.parse::<LitStr>()?.value();
            if inner.path.is_ident("serialize") {
                pair.ser = parse(&value);
            } else if inner.path.is_ident("deserialize") {
                pair.de = parse(&value);
            }
            Ok(())
        })?;
    }
    Ok(pair)
}

/// A property name as TypeScript accepts it: quoted unless it's an identifier
pub fn ts_key(name: &str) -> String {
    let mut chars = name.chars();
    let is_ident = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    if is_ident {
        name.to_string()
    } else {
        format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
    }
}
