use crate::models::pending_operation::PendingOperation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueWindow {
    pub ready_len: usize,
    pub next_wake_at: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetryDecision {
    RetryAt(u64),
    MoveToDeadLetter,
}

pub fn queue_window(ops: &[PendingOperation], now: u64) -> QueueWindow {
    for (index, op) in ops.iter().enumerate() {
        if op.scheduled_at > now {
            return QueueWindow {
                ready_len: index,
                next_wake_at: Some(op.scheduled_at),
            };
        }
    }

    QueueWindow {
        ready_len: ops.len(),
        next_wake_at: None,
    }
}

pub fn prioritize_ready_ops(ready: &mut [PendingOperation], active_username: Option<&str>) {
    let is_active = |op: &PendingOperation| active_username == Some(op.username.as_ref());
    ready.sort_by(|a, b| {
        is_active(b)
            .cmp(&is_active(a))
            .then(a.scheduled_at.cmp(&b.scheduled_at))
            .then(a.sequence_number.cmp(&b.sequence_number))
    });
}

pub fn retry_decision(
    attempts: u32,
    now: u64,
    max_retries: u8,
    backoff_base_ms: u64,
    max_backoff_ms: u64,
) -> RetryDecision {
    if u32::from(max_retries) <= attempts {
        return RetryDecision::MoveToDeadLetter;
    }

    let delay = (2u64.pow(attempts.min(10)) * backoff_base_ms).min(max_backoff_ms);
    RetryDecision::RetryAt(now + delay)
}

#[cfg(test)]
mod tests {
    use super::{prioritize_ready_ops, queue_window, retry_decision, RetryDecision};
    use crate::models::pending_operation::{OpType, PendingOperation};

    fn make_op(username: &str, scheduled_at: u64, sequence_number: u64) -> PendingOperation {
        let mut op = PendingOperation::new(username, OpType::Profile, Vec::<u8>::new(), sequence_number);
        op.scheduled_at = scheduled_at;
        op.sequence_number = sequence_number;
        op
    }

    #[test]
    fn queue_window_stops_at_first_future_operation() {
        let ops = vec![
            make_op("alice", 0, 1),
            make_op("alice", 42, 2),
            make_op("alice", 84, 3),
        ];

        let window = queue_window(&ops, 10);
        assert_eq!(window.ready_len, 1);
        assert_eq!(window.next_wake_at, Some(42));
    }

    #[test]
    fn queue_window_returns_all_ready_when_no_future_operations() {
        let ops = vec![make_op("alice", 0, 1), make_op("bob", 10, 2)];

        let window = queue_window(&ops, 10);
        assert_eq!(window.ready_len, 2);
        assert_eq!(window.next_wake_at, None);
    }

    #[test]
    fn prioritize_ready_ops_prefers_active_user_then_schedule_then_sequence() {
        let mut ops = vec![
            make_op("bob", 0, 2),
            make_op("alice", 50, 1),
            make_op("alice", 0, 3),
            make_op("bob", 0, 1),
        ];

        prioritize_ready_ops(&mut ops, Some("alice"));

        let ordered: Vec<(&str, u64, u64)> = ops
            .iter()
            .map(|op| (op.username.as_ref(), op.scheduled_at, op.sequence_number))
            .collect();
        assert_eq!(
            ordered,
            vec![
                ("alice", 0, 3),
                ("alice", 50, 1),
                ("bob", 0, 1),
                ("bob", 0, 2),
            ]
        );
    }

    #[test]
    fn retry_decision_moves_to_dead_letter_at_retry_limit() {
        let decision = retry_decision(5, 1_000, 5, 1_000, 3_600_000);
        assert_eq!(decision, RetryDecision::MoveToDeadLetter);
    }

    #[test]
    fn retry_decision_calculates_capped_backoff_schedule() {
        let decision = retry_decision(10, 1_000, 11, 10_000, 3_600_000);
        assert_eq!(decision, RetryDecision::RetryAt(3_601_000));
    }
}
