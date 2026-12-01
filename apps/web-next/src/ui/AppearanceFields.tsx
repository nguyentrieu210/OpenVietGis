import {Select} from "@openvietgis/ui-react";
import {cleanPreferences, type Preferences} from "@openvietgis/ui-react/preferences/model";

type Appearance = Pick<Preferences, "theme" | "density">;
type Props = {
  host: "web" | "desktop";
  value: Appearance;
  onChange: (value: Appearance) => void;
};

export function AppearanceFields({host, value, onChange}: Props) {
  const desktop = host === "desktop";
  function change(field: keyof Appearance, raw: string) {
    const {theme, density} = cleanPreferences({...value, [field]: raw});
    onChange({theme, density});
  }
  return <>
    <label className={desktop ? undefined : "ovg-theme-picker"}>Giao diện
      <Select aria-label={desktop ? "Giao diện Desktop" : "Giao diện sáng tối"}
        value={value.theme} onChange={event => change("theme", event.target.value)}>
        <option value="system">Theo hệ thống</option><option value="light">Sáng</option><option value="dark">Tối</option>
      </Select>
    </label>
    <label className={desktop ? undefined : "ovg-theme-picker"}>Mật độ
      <Select aria-label={desktop ? "Mật độ Desktop" : "Mật độ giao diện"}
        value={value.density} onChange={event => change("density", event.target.value)}>
        <option value="compact">Gọn</option><option value="comfortable">Thoáng</option><option value="touch">Cảm ứng</option>
      </Select>
    </label>
  </>;
}
