<#
.SYNOPSIS
    Regenerates the FFmpeg FFI declarations in crates/recadra-ffmpeg/src/ffi.

.DESCRIPTION
    The generated files are committed, so normal builds need neither bindgen nor
    libclang. Run this only when moving to a new FFmpeg major version.

    Requires bindgen-cli and libclang. Both can be installed project-locally:
      cargo install bindgen-cli --version 0.73.2 --locked --root .tools
      python -m pip download libclang==18.1.1 --no-deps -d .tools/libclang-dl
      (then unpack the wheel into .tools/libclang)
#>
[CmdletBinding()]
param(
    [string]$Bindgen,
    [string]$LibClangDir
)
$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
if (-not $Bindgen) { $Bindgen = Join-Path $Root '.tools\bin\bindgen.exe' }
if (-not $LibClangDir) {
    $dll = Get-ChildItem -Path (Join-Path $Root '.tools\libclang') -Recurse -Filter 'libclang.dll' -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($dll) { $LibClangDir = $dll.DirectoryName }
}
if (-not (Test-Path -LiteralPath $Bindgen)) { throw "bindgen was not found at $Bindgen" }
if (-not $LibClangDir) { throw 'libclang.dll was not found. Pass -LibClangDir.' }

$Include = Join-Path $Root 'third_party\ffmpeg\include'
if (-not (Test-Path -LiteralPath $Include)) { throw 'Run scripts/fetch-ffmpeg.ps1 first.' }
$Wrapper = Join-Path $Root 'crates\recadra-ffmpeg\wrapper.h'
$Out     = Join-Path $Root 'crates\recadra-ffmpeg\src\ffi'
$env:LIBCLANG_PATH = $LibClangDir

$common = @(
    '--rust-target', '1.85', '--rust-edition', '2024',
    '--default-enum-style', 'newtype', '--no-doc-comments', '--no-layout-tests',
    '--use-core', '--merge-extern-blocks', '--formatter', 'rustfmt'
)
$clang = @('--', "-I$Include", '--target=x86_64-pc-windows-msvc', '-Wno-deprecated-declarations')

$types = 'AV.*|Sws.*|SWS_.*|Swr.*|SWR_.*|AVIO_.*|AVFMT_.*|FF_.*|LIBAV.*|LIBSW.*'
& $Bindgen $Wrapper @common '--generate' 'types,vars' '--allowlist-type' $types '--allowlist-var' $types `
    '--blocklist-type' 'AVClass|AVOption.*|__crt.*' '--opaque-type' 'AVIOContext|AVBPrint' `
    '--raw-line' 'pub enum AVClass {}' '--raw-line' 'pub enum AVOption {}' '--raw-line' 'pub enum AVOptionRanges {}' '--raw-line' 'pub type va_list = *mut ::core::ffi::c_char;' `
    '--output' (Join-Path $Out 'types.rs') @clang
if ($LASTEXITCODE -ne 0) { throw 'bindgen failed for types' }

# One loadable table per DLL.
$libs = [ordered]@{
    avutil = @{ Name = 'AvUtil'; Fns = @(
        'avutil_version','avutil_license','avutil_configuration','av_version_info','av_strerror',
        'av_log_set_level','av_log_set_callback','av_log_format_line2',
        'av_frame_alloc','av_frame_is_writable', 'av_frame_clone','av_frame_free','av_frame_get_buffer','av_frame_unref','av_frame_make_writable','av_frame_move_ref',
        'av_dict_set','av_dict_free','av_dict_iterate','av_dict_count',
        'av_opt_set','av_opt_set_int','av_opt_find',
        'av_rescale_q','av_malloc','av_mallocz','av_free','av_freep','av_strdup',
        'av_channel_layout_default','av_channel_layout_copy','av_channel_layout_uninit','av_channel_layout_describe',
        'av_hwdevice_ctx_create','av_hwdevice_ctx_alloc','av_hwdevice_ctx_init','av_hwdevice_ctx_create_derived','av_hwdevice_get_type_name',
        'av_hwframe_ctx_alloc','av_hwframe_ctx_init','av_hwframe_ctx_create_derived','av_hwframe_get_buffer','av_hwframe_transfer_data',
        'av_buffer_ref','av_buffer_unref',
        'av_get_pix_fmt_name','av_pix_fmt_desc_get','av_get_sample_fmt_name','av_get_bytes_per_sample','av_sample_fmt_is_planar') }
    avcodec = @{ Name = 'AvCodec'; Fns = @(
        'avcodec_version','avcodec_license','avcodec_configuration',
        'avcodec_find_encoder_by_name','avcodec_find_encoder','avcodec_find_decoder','avcodec_find_decoder_by_name',
        'avcodec_alloc_context3','avcodec_free_context','avcodec_open2','avcodec_get_name','avcodec_get_hw_config',
        'avcodec_parameters_alloc','avcodec_parameters_free','avcodec_parameters_copy',
        'avcodec_parameters_from_context','avcodec_parameters_to_context',
        'avcodec_send_frame','avcodec_receive_packet','avcodec_send_packet','avcodec_receive_frame','avcodec_flush_buffers',
        'av_packet_alloc','av_packet_free','av_packet_unref','av_packet_ref','av_packet_clone','av_packet_rescale_ts','av_new_packet') }
    avformat = @{ Name = 'AvFormat'; Fns = @(
        'avformat_version','avformat_license','avformat_network_init',
        'avformat_alloc_context','avformat_free_context','avformat_alloc_output_context2','avformat_new_stream',
        'avformat_write_header','av_interleaved_write_frame','av_write_frame','av_write_trailer',
        'avio_open2','avio_closep','avio_flush','avformat_query_codec','av_guess_format',
        'avformat_open_input','avformat_close_input','avformat_find_stream_info','av_find_best_stream','av_read_frame',
        'avformat_seek_file','avio_enum_protocols') }
    swscale = @{ Name = 'SwScale'; Fns = @(
        'swscale_version','sws_getContext','sws_freeContext','sws_scale','sws_setColorspaceDetails','sws_getCoefficients') }
    swresample = @{ Name = 'SwResample'; Fns = @(
        'swresample_version','swr_alloc_set_opts2','swr_init','swr_convert','swr_free','swr_get_delay','swr_get_out_samples') }
}
foreach ($lib in $libs.Keys) {
    $fn = ($libs[$lib].Fns -join '|')
    & $Bindgen $Wrapper @common '--generate' 'functions' '--allowlist-function' $fn '--no-recursive-allowlist' `
        '--dynamic-loading' $libs[$lib].Name '--dynamic-link-require-all' `
        '--raw-line' 'use super::types::*;' '--output' (Join-Path $Out "$lib.rs") @clang
    if ($LASTEXITCODE -ne 0) { throw "bindgen failed for $lib" }
}
Write-Host "Bindings written to $Out"
