//! Pure config-value helpers used by the editor; `StudioApp` remains their state owner.

mod length;
mod patch;
mod persistence;
mod sources;

pub(crate) use length::{
    LengthUnit, format_f64_editor_value, format_length_value, is_intermediate_numeric,
    length_slider_bounds, numeric_value_text, parse_length_value, toggle_length_value,
};
#[cfg(test)]
pub(crate) use patch::split_theme_patch;
pub(crate) use patch::{
    COLOR_FIELDS, Patch, ThemeFile, array_len, binding_path, compute_patch, config_base_style,
    default_niri_xmb, defaults, document_patches, expand_home, get_path, map_len,
    parse_number_value, parse_signed_value, parse_unsigned_value, remove_map_key,
    seed_missing_template_siblings, set_json_path, set_map_value, style_for_theme, template_model,
    theme_switch_base,
};
pub(crate) use persistence::{load_config, load_default_config, restart, run_niri, validate_patch};
pub(crate) use sources::{
    ConflictSeverity, Consumer, ConsumerSource, DirectionBind, apply_consumer_source,
    consumer_conflicts, consumer_source, cross_map_direction_binds, direction_binds,
    direction_replacements, reset_consumer,
};
