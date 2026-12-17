//! 长度前缀 JSON 帧编解码与异步 Socket 读写助手。

use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// 单条控制 / RPC 帧上限（16 MiB），防止恶意/损坏字节流耗尽内存。
pub const MAX_REMOTE_IPC_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// 协议版本号（用于宿主与 Sidecar 握手兼容校验）。
pub const REMOTE_IPC_PROTOCOL_VERSION: u32 = 1;

/// 将任意可序列化消息编码为 `u32_le_len + JSON` 字节帧。
pub fn encode_frame<T: Serialize>(msg: &T) -> Result<Vec<u8>, String> {
    let payload = serde_json::to_vec(msg).map_err(|e| format!("序列化 IPC 帧失败: {e}"))?;
    if payload.len() > MAX_REMOTE_IPC_FRAME_BYTES {
        return Err(format!(
            "IPC 帧体积超限: {} > {MAX_REMOTE_IPC_FRAME_BYTES}",
            payload.len()
        ));
    }
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

/// 异步读取单条长度前缀 JSON 帧并反序列化。
pub async fn read_frame<R, T>(reader: &mut R) -> Result<T, String>
where
    R: AsyncRead + Unpin,
    T: DeserializeOwned,
{
    let mut len_buf = [0u8; 4];
    reader
        .read_exact(&mut len_buf)
        .await
        .map_err(|e| format!("读取 IPC 帧长度失败: {e}"))?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_REMOTE_IPC_FRAME_BYTES {
        return Err(format!("非法 IPC 帧长度: {len}"));
    }
    let mut buf = vec![0u8; len];
    reader
        .read_exact(&mut buf)
        .await
        .map_err(|e| format!("读取 IPC 帧正文失败: {e}"))?;
    serde_json::from_slice(&buf).map_err(|e| format!("反序列化 IPC 帧失败: {e}"))
}

/// 异步写入单条编码后的长度前缀 JSON 帧并冲刷。
pub async fn write_frame<W, T>(writer: &mut W, msg: &T) -> Result<(), String>
where
    W: AsyncWrite + Unpin,
    T: Serialize,
{
    let bytes = encode_frame(msg)?;
    writer
        .write_all(&bytes)
        .await
        .map_err(|e| format!("写入 IPC 帧失败: {e}"))?;
    writer
        .flush()
        .await
        .map_err(|e| format!("冲刷 IPC 帧失败: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn codec_roundtrip_and_length_bounds() {
        let (mut tx, mut rx) = tokio::io::duplex(4096);
        let msg = serde_json::json!({"ok": true, "msg": "hello-remote-ipc"});
        write_frame(&mut tx, &msg).await.expect("write");
        let got: serde_json::Value = read_frame(&mut rx).await.expect("read");
        assert_eq!(got, msg);

        // 零长度帧必须被拒绝。
        let (mut tx_bad, mut rx_bad) = tokio::io::duplex(16);
        tx_bad.write_all(&0u32.to_le_bytes()).await.unwrap();
        let err = read_frame::<_, serde_json::Value>(&mut rx_bad)
            .await
            .expect_err("zero len rejected");
        assert!(err.contains("非法 IPC 帧长度"));
    }
}
