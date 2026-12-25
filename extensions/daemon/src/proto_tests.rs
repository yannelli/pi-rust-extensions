use std::time::Duration;

use tokio::io::AsyncWriteExt;

use super::frame;

#[tokio::test]
async fn frames_survive_a_cancelled_read() {
    let (mut tx, rx) = tokio::io::duplex(64);
    let mut reader = frame::Reader::new(rx);
    let payload: Vec<u8> = (0..200u8).collect();
    let mut bytes = vec![frame::OUTPUT];
    bytes.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    bytes.extend_from_slice(&payload);
    let writer = tokio::spawn(async move {
        for chunk in bytes.chunks(7) {
            tx.write_all(chunk).await.unwrap();
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        frame::write(&mut tx, frame::CONTROL, b"{}").await.unwrap();
    });
    let mut cancelled = 0;
    let first = loop {
        tokio::select! {
            frame = reader.next() => break frame.unwrap().unwrap(),
            _ = tokio::time::sleep(Duration::from_millis(1)) => cancelled += 1,
        }
    };
    assert!(cancelled > 0, "the read was never cancelled");
    assert_eq!(first, (frame::OUTPUT, payload));
    assert_eq!(
        reader.next().await.unwrap(),
        Some((frame::CONTROL, b"{}".to_vec()))
    );
    writer.await.unwrap();
    assert_eq!(reader.next().await.unwrap(), None);
}

#[tokio::test]
async fn oversized_and_cut_frames_are_errors() {
    let (mut tx, rx) = tokio::io::duplex(64);
    let mut reader = frame::Reader::new(rx);
    tx.write_all(&[frame::OUTPUT, 0xff, 0xff, 0xff, 0xff])
        .await
        .unwrap();
    assert!(reader.next().await.is_err());
    let (mut tx, rx) = tokio::io::duplex(64);
    let mut reader = frame::Reader::new(rx);
    tx.write_all(&[frame::OUTPUT, 0, 0, 0, 9, 1, 2])
        .await
        .unwrap();
    drop(tx);
    let error = reader.next().await.unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::UnexpectedEof);
}

#[test]
fn transient_is_left_out_of_session_info_when_false() {
    let info = super::SessionInfo::default();
    let json = serde_json::to_value(&info).unwrap();
    assert!(json.get("transient").is_none());
    let back: super::SessionInfo =
        serde_json::from_value(serde_json::json!({"id": "x", "transient": true})).unwrap();
    assert!(back.transient);
}
