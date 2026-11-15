"""Compatibility wrapper for UI rollout helpers."""
from .ui_legacy import (
    _phase_order,
    aria_template_exists,
    aria_template_name,
    is_aria_ui_enabled,
    render_ui_template,
    should_use_aria_ui,
    ui_phase,
)

__all__ = [
    '_phase_order',
    'aria_template_exists',
    'aria_template_name',
    'is_aria_ui_enabled',
    'render_ui_template',
    'should_use_aria_ui',
    'ui_phase',
]
