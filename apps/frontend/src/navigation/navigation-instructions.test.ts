import {describe, expect, it} from "vitest";
import {vietnameseManeuver} from "./navigation-instructions";

const original = {instruction: "Provider instruction", length: 0.5, time: 45};

describe("Vietnamese route instructions", () => {
  it("maps both providers' documented left, right and destination maneuvers", () => {
    expect(vietnameseManeuver({...original, type: 10})).toBe("Rẽ phải");
    expect(vietnameseManeuver({...original, type: "Left"})).toBe("Rẽ trái");
    expect(vietnameseManeuver({...original, type: "DestinationReachedRight"})).toBe("Đến điểm dừng ở bên phải");
  });

  it("uses a roundabout exit only when the provider supplies a valid number", () => {
    expect(vietnameseManeuver({...original, type: 26, roundabout_exit_count: 3})).toBe("Vào vòng xuyến, ra ở lối thứ 3");
    expect(vietnameseManeuver({...original, type: 26, roundabout_exit_count: -1})).toBe("Vào vòng xuyến");
    expect(vietnameseManeuver({...original, type: "Roundabout"})).toBe("Đi qua vòng xuyến");
  });

  it("leaves an unknown step to the provider's original wording", () => {
    expect(vietnameseManeuver({...original, type: "constructor"})).toBeUndefined();
    expect(vietnameseManeuver({...original, type: 999})).toBeUndefined();
    expect(vietnameseManeuver(original)).toBeUndefined();
  });
});
