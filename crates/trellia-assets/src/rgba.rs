//! 同步解码和手工图像共用的 RGBA8 边界（UC-30、UC-32）。
use crate::Image;

/// 图片元数据或像素缓冲区的错误（UC-32）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ImageIssue {
    /// 宽或高为零。
    #[error("图像宽高必须非零")]
    ZeroSide,
    /// 尺寸或乘积无法用 usize 表示。
    #[error("RGBA8 字节数溢出")]
    ByteOverflow,
    /// 超过连续缓冲区的地址范围。
    #[error("RGBA8 字节数超过 isize::MAX")]
    AllocationTooLarge,
    /// 任一边超过当前约束。
    #[error("图像超过单边上限 {max_side}")]
    SideLimit {
        /// 单边上限，单位为像素。
        max_side: usize,
    },
    /// 像素缓冲区与尺寸不符。
    #[error("RGBA8 长度应为 {expected}，实际为 {actual}")]
    RgbaLength {
        /// 期望字节数。
        expected: usize,
        /// 实际字节数。
        actual: usize,
    },
}

/// 只用元数据计算 RGBA8 字节数（UC-30、UC-32）。None 表示尚无边长约束。
///
/// # Errors
/// 零边、乘积溢出、超过连续分配范围或边长上限时返回具体原因。
pub fn checked_rgba8_len(
    width: u32,
    height: u32,
    max_side: Option<usize>,
) -> Result<usize, ImageIssue> {
    if width == 0 || height == 0 {
        return Err(ImageIssue::ZeroSide);
    }
    let w = usize::try_from(width).map_err(|_| ImageIssue::ByteOverflow)?;
    let h = usize::try_from(height).map_err(|_| ImageIssue::ByteOverflow)?;
    let len = w
        .checked_mul(h)
        .and_then(|n| n.checked_mul(4))
        .ok_or(ImageIssue::ByteOverflow)?;
    if len > isize::MAX as usize {
        return Err(ImageIssue::AllocationTooLarge);
    }
    if let Some(max_side) = max_side
        && w.max(h) > max_side
    {
        return Err(ImageIssue::SideLimit { max_side });
    }
    Ok(len)
}

/// 核对图像的尺寸、边长约束和 RGBA8 实际长度（UC-30、UC-32）。
///
/// # Errors
/// 尺寸无效或实际字节数不匹配时返回具体原因。
pub fn validate_image(image: &Image, max_side: Option<usize>) -> Result<(), ImageIssue> {
    let expected = checked_rgba8_len(image.width, image.height, max_side)?;
    let actual = image.rgba.len();
    if expected != actual {
        return Err(ImageIssue::RgbaLength { expected, actual });
    }
    Ok(())
}
