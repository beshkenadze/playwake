#!/usr/bin/env python3
"""Rewrites fields of every H.264 SPS in an Annex B stream; slices stay as they are.

  sps.py IN OUT name=value ...
    profile_idc=66, constraint_set_flags=0xc0, max_num_ref_frames=1,
    max_num_reorder_frames=0, max_dec_frame_buffering=1,
    vui_parameters_present_flag=0   (drops the whole VUI)
Only these fields: the others change the SPS's syntax or the slices' meaning.
"""

import re
import sys

HIGH_PROFILES = {100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135}


class Reader:
    def __init__(self, data):
        self.bits = "".join(f"{byte:08b}" for byte in data)
        self.at = 0

    def u(self, n):
        value = int(self.bits[self.at:self.at + n], 2) if n else 0
        self.at += n
        return value

    def ue(self):
        zeros = 0
        while self.bits[self.at] == "0":
            zeros += 1
            self.at += 1
        return self.u(zeros + 1) - 1

    def se(self):
        value = self.ue()
        return (value + 1) // 2 if value % 2 else -(value // 2)


def write(fields):
    bits = []
    for _name, kind, value in fields:
        if kind == "ue" or kind == "se":
            if kind == "se":
                value = 2 * value - 1 if value > 0 else -2 * value
            code = f"{value + 1:b}"
            bits.append("0" * (len(code) - 1) + code)
        else:
            bits.append(f"{value:0{kind}b}" if kind else "")
    bits.append("1")
    out = "".join(bits)
    out += "0" * (-len(out) % 8)
    return bytes(int(out[i:i + 8], 2) for i in range(0, len(out), 8))


def parse(rbsp):
    r = Reader(rbsp)
    fields = []

    def f(name, kind):
        value = r.ue() if kind == "ue" else r.se() if kind == "se" else r.u(kind)
        fields.append((name, kind, value))
        return value

    def hrd(prefix):
        count = f(prefix + "cpb_cnt_minus1", "ue")
        f(prefix + "bit_rate_scale", 4)
        f(prefix + "cpb_size_scale", 4)
        for i in range(count + 1):
            f(f"{prefix}bit_rate_value_minus1_{i}", "ue")
            f(f"{prefix}cpb_size_value_minus1_{i}", "ue")
            f(f"{prefix}cbr_flag_{i}", 1)
        for name in ("initial_cpb_removal_delay_length_minus1", "cpb_removal_delay_length_minus1",
                     "dpb_output_delay_length_minus1", "time_offset_length"):
            f(prefix + name, 5)

    profile = f("profile_idc", 8)
    f("constraint_set_flags", 8)
    f("level_idc", 8)
    f("seq_parameter_set_id", "ue")
    if profile in HIGH_PROFILES:
        chroma = f("chroma_format_idc", "ue")
        if chroma == 3:
            f("separate_colour_plane_flag", 1)
        f("bit_depth_luma_minus8", "ue")
        f("bit_depth_chroma_minus8", "ue")
        f("qpprime_y_zero_transform_bypass_flag", 1)
        if f("seq_scaling_matrix_present_flag", 1):
            for i in range(8 if chroma != 3 else 12):
                if f(f"seq_scaling_list_present_flag_{i}", 1):
                    last = following = 8
                    for j in range(16 if i < 6 else 64):
                        if following:
                            following = (last + f(f"delta_scale_{i}_{j}", "se") + 256) % 256
                        last = following or last
    f("log2_max_frame_num_minus4", "ue")
    poc_type = f("pic_order_cnt_type", "ue")
    if poc_type == 0:
        f("log2_max_pic_order_cnt_lsb_minus4", "ue")
    elif poc_type == 1:
        f("delta_pic_order_always_zero_flag", 1)
        f("offset_for_non_ref_pic", "se")
        f("offset_for_top_to_bottom_field", "se")
        for i in range(f("num_ref_frames_in_pic_order_cnt_cycle", "ue")):
            f(f"offset_for_ref_frame_{i}", "se")
    f("max_num_ref_frames", "ue")
    f("gaps_in_frame_num_value_allowed_flag", 1)
    f("pic_width_in_mbs_minus1", "ue")
    f("pic_height_in_map_units_minus1", "ue")
    if not f("frame_mbs_only_flag", 1):
        f("mb_adaptive_frame_field_flag", 1)
    f("direct_8x8_inference_flag", 1)
    if f("frame_cropping_flag", 1):
        for side in ("left", "right", "top", "bottom"):
            f(f"frame_crop_{side}_offset", "ue")
    if f("vui_parameters_present_flag", 1):
        if f("aspect_ratio_info_present_flag", 1) and f("aspect_ratio_idc", 8) == 255:
            f("sar_width", 16)
            f("sar_height", 16)
        if f("overscan_info_present_flag", 1):
            f("overscan_appropriate_flag", 1)
        if f("video_signal_type_present_flag", 1):
            f("video_format", 3)
            f("video_full_range_flag", 1)
            if f("colour_description_present_flag", 1):
                for name in ("colour_primaries", "transfer_characteristics", "matrix_coefficients"):
                    f(name, 8)
        if f("chroma_loc_info_present_flag", 1):
            f("chroma_sample_loc_type_top_field", "ue")
            f("chroma_sample_loc_type_bottom_field", "ue")
        if f("timing_info_present_flag", 1):
            f("num_units_in_tick", 32)
            f("time_scale", 32)
            f("fixed_frame_rate_flag", 1)
        nal = f("nal_hrd_parameters_present_flag", 1)
        if nal:
            hrd("nal_")
        vcl = f("vcl_hrd_parameters_present_flag", 1)
        if vcl:
            hrd("vcl_")
        if nal or vcl:
            f("low_delay_hrd_flag", 1)
        f("pic_struct_present_flag", 1)
        if f("bitstream_restriction_flag", 1):
            f("motion_vectors_over_pic_boundaries_flag", 1)
            f("max_bytes_per_pic_denom", "ue")
            f("max_bits_per_mb_denom", "ue")
            f("log2_max_mv_length_horizontal", "ue")
            f("log2_max_mv_length_vertical", "ue")
            f("max_num_reorder_frames", "ue")
            f("max_dec_frame_buffering", "ue")
    return fields


CHANGEABLE = {"profile_idc", "constraint_set_flags", "max_num_ref_frames", "max_num_reorder_frames",
              "max_dec_frame_buffering", "vui_parameters_present_flag"}


def rewrite(rbsp, changes):
    fields = parse(rbsp)
    if (set(changes) - CHANGEABLE) or changes.get("vui_parameters_present_flag", 0) != 0:
        raise SystemExit(f"only {', '.join(sorted(CHANGEABLE))} can change; the VUI flag only to 0")
    if "profile_idc" in changes and (fields[0][2] in HIGH_PROFILES) != (changes["profile_idc"] in HIGH_PROFILES):
        raise SystemExit("a profile change across High and non-High profiles changes the SPS syntax")
    names = [name for name, _kind, _value in fields]
    missing = set(changes) - set(names)
    if missing:
        raise SystemExit(f"fields not in this SPS: {', '.join(sorted(missing))}")
    out = []
    for name, kind, value in fields:
        out.append((name, kind, changes.get(name, value)))
        if name == "vui_parameters_present_flag" and changes.get(name) == 0:
            break
    return write(out)


def unescape(payload):
    return re.sub(b"\x00\x00\x03", b"\x00\x00", payload)


def escape(rbsp):
    out = bytearray()
    zeros = 0
    for byte in rbsp:
        if zeros >= 2 and byte <= 3:
            out.append(3)
            zeros = 0
        out.append(byte)
        zeros = zeros + 1 if byte == 0 else 0
    return bytes(out)


def main():
    source, target, *pairs = sys.argv[1:]
    changes = {name: int(value, 0) for name, value in (pair.split("=") for pair in pairs)}
    data = open(source, "rb").read()
    starts = [m.end() for m in re.finditer(b"\x00\x00\x01", data)]
    out = bytearray()
    for index, start in enumerate(starts):
        end = starts[index + 1] - 3 if index + 1 < len(starts) else len(data)
        while end > start and data[end - 1] == 0 and index + 1 < len(starts):
            end -= 1
        unit = data[start:end]
        if unit[0] & 0x1F == 7:
            unit = unit[:1] + escape(rewrite(unescape(unit[1:]), changes))
        out += b"\x00\x00\x00\x01" + unit
    open(target, "wb").write(out)


if __name__ == "__main__":
    main()
