//! Pure confidence check on an STT decode (issue #486).
//!
//! Whisper does not go quiet on silence or noise. With whisper.cpp's
//! temperature retry off it returns one low-probability guess, which this
//! check tells apart from speech by the mean of its tokens'
//! log-probabilities. Kept outside the feature-gated Whisper backend so
//! it is tested on every build.

use primer_core::consts::speech::WHISPER_MIN_MEAN_TOKEN_LOGPROB;

/// `true` when the decode's tokens average below
/// [`WHISPER_MIN_MEAN_TOKEN_LOGPROB`], so the text is a guess and not
/// something the child said.
///
/// No tokens means nothing was decoded and nothing to reject, so `false`.
/// A NaN log-probability also gives `false`: a decode we cannot score is
/// kept, because a dropped utterance costs the child a repeat.
pub fn is_low_confidence(token_logprobs: impl IntoIterator<Item = f32>) -> bool {
    let (sum, count) = token_logprobs
        .into_iter()
        .fold((0.0f32, 0u32), |(sum, count), p| (sum + p, count + 1));
    count > 0 && sum / (count as f32) < WHISPER_MIN_MEAN_TOKEN_LOGPROB
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_scores_are_kept() {
        // Worst speech score measured: a question under heavy white noise.
        assert!(!is_low_confidence([-0.9, -0.2, -0.61, -0.7]));
        assert!(!is_low_confidence([-0.05; 30]));
    }

    #[test]
    fn an_invented_sentence_is_rejected() {
        // "Das ist der erste Mal, dass ich in der" on 3 s of silence: -2.35.
        assert!(is_low_confidence([-2.0, -2.7, -2.35]));
    }

    #[test]
    fn the_floor_itself_is_kept() {
        assert!(!is_low_confidence([WHISPER_MIN_MEAN_TOKEN_LOGPROB; 4]));
        assert!(is_low_confidence(
            [WHISPER_MIN_MEAN_TOKEN_LOGPROB - 0.01; 4]
        ));
    }

    #[test]
    fn one_unlikely_token_does_not_reject_a_long_utterance() {
        let mut scores = vec![-0.1; 30];
        scores[7] = -9.0;
        assert!(!is_low_confidence(scores));
    }

    #[test]
    fn nothing_decoded_is_not_rejected() {
        assert!(!is_low_confidence([]));
    }

    #[test]
    fn a_score_that_cannot_be_computed_keeps_the_decode() {
        assert!(!is_low_confidence([f32::NAN, -5.0]));
        assert!(is_low_confidence([f32::NEG_INFINITY, -0.1]));
    }
}
