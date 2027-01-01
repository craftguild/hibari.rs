import { useState } from "react";
import { Dropdown } from "./dropdown";
import { userId, type Preferences, type Preset } from "../eq-settings";

interface Props {
  builtins: Preset[];
  settings: Preferences;
  update(settings: Preferences): void;
}

export function EqPresets({ builtins, settings, update }: Props) {
  const [name, setName] = useState(() => settings.saved.find(preset => preset.id === settings.selected)?.name ?? "");
  const id = userId(name);
  const saved = settings.saved.find(preset => preset.id === id);

  function choose(preset: Preset) {
    setName(preset.id.startsWith("user:") ? preset.name : "");
    update({ ...settings, selected: preset.id, gains: preset.gains });
  }

  function save() {
    if (!name.trim()) return;
    const preset = { id, name: name.trim(), gains: settings.gains };
    const next = saved ? settings.saved.map(item => item.id === id ? preset : item) : [...settings.saved, preset];
    update({ ...settings, selected: id, saved: next });
  }

  function remove() {
    setName("");
    update({
      ...settings,
      selected: settings.selected === id ? "custom" : settings.selected,
      saved: settings.saved.filter(preset => preset.id !== id),
    });
  }

  return (
    <div className="space-y-3">
      <Dropdown
        id="eq-presets"
        label="Preset"
        options={[...builtins, ...settings.saved]}
        selected={settings.selected}
        fallback="Custom"
        onSelect={choose}
      />
      <form className="flex items-center gap-2" onSubmit={event => { event.preventDefault(); save(); }}>
        <input
          className="field px-3 shadow-control"
          aria-label="Preset name"
          placeholder="Preset name"
          value={name}
          maxLength={40}
          onChange={event => setName(event.target.value)}
        />
        <button type="submit" className="h-10 rounded-control px-2 font-medium text-violet-700 hover:bg-violet-50 disabled:text-slate-400" disabled={!name.trim()}>
          {saved ? "Update" : "Save"}
        </button>
        {saved && (
          <button type="button" className="h-10 rounded-control px-2 text-slate-600 hover:bg-slate-100" onClick={remove}>Delete</button>
        )}
      </form>
    </div>
  );
}
