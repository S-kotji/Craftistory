use std::{fmt,ops::Deref};

/// Presentation identity is attached by the actual error producer. Canonical
/// Russian Display is unchanged for existing callers, reports and MCP.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub enum DiagnosticCode {
    CoreDiagnosticMap,
    CoreDiagnosticUntitled,
    CoreDiagnosticWithoutId,
    CoreMissingRouteBothEnds,
    CoreMissingRouteSource,
    CoreMissingRouteTarget,

    CoreBoardNoStoryNodes,
    CoreCaseInsensitiveVariableDuplicates,
    CoreConditionNo,
    CoreConditionYes,
    CoreMapChangedOtherWindow,
    CoreMapDrawingChangedOtherWindow,
    CoreMapUnknownDataFormat,
    CoreNoStartingPoint,
    CoreNode,
    CoreNodeTypeAction,
    CoreNodeTypeChoice,
    CoreNodeTypeCondition,
    CoreNodeTypeDialogue,
    CoreNodeTypeEnding,
    CoreNodeTypeHub,
    CoreNodeTypeLine,
    CoreNodeTypeScene,
    CoreNodeTypeTransition,
    CoreQuotedAndSeparator,
    CoreSourceMapUnavailable,
    CoreStoryActionMissing,
    CoreStoryActionParentheses,
    CoreStoryChoiceBranchesMissing,
    CoreStoryChoiceRequiresTwoOptions,
    CoreStoryChoiceTwoOutcomes,
    CoreStoryConditionBranchMissing,
    CoreStoryConditionMissing,
    CoreStoryConditionParentheses,
    CoreStoryConnectionMissingCard,
    CoreStoryDeadEnd,
    CoreStoryDuplicateConditionBranch,
    CoreStoryEmptyDialogue,
    CoreStoryEmptyLine,
    CoreStoryEndingOutgoing,
    CoreStoryHubNoOutgoing,
    CoreStoryStructureLooksConnected,
    CoreStoryTransitionNeedsLink,
    CoreStoryUnknownVariables,
    CoreStoryUnlabeledOutcomes,
    CoreStoryUnreachableNode,

    CoreActionAssignmentOperators,
    CoreAssignmentChangesVariableType,
    CoreAssignmentExpected,
    CoreBooleanExpected,
    CoreCardAdditionalFieldsUnreadable,
    CoreChooseStartStoryNode,
    CoreClosingParenthesisExpected,
    CoreComparedValuesDifferentTypes,
    CoreConditionEvaluationFailed,
    CoreConditionNoBranchMissing,
    CoreConditionResultMultipleOutcomes,
    CoreConditionYesBranchMissing,
    CoreDuplicateConnectionNumber,
    CoreDuplicateNodeNumber,
    CoreExpressionAtomExpected,
    CoreExpressionDepthLimit,
    CoreExpressionNameUnavailable,
    CoreExpressionTooComplex,
    CoreExpressionTooLong,
    CoreExtraClosingParenthesis,
    CoreInvalidNumber,
    CoreNumberOutOfRange,
    CoreNumericAssignmentOperatorsOnly,
    CoreNumericComparisonOnly,
    CoreRenpyAssignmentOnly,
    CoreRenpyInvalidOperator,
    CoreStoryActionExampleRequired,
    CoreStoryActionFailed,
    CoreStoryBranchUnavailable,
    CoreStoryConnectionNotToNode,
    CoreStoryContinuationMissing,
    CoreStoryEndingStops,
    CoreStoryOptionNoTransition,
    CoreStoryStepLimit,
    CoreTransitionNotAssigned,
    CoreTypedDialogueLinesUnreadable,
    CoreUnclosedQuotes,
    CoreUnknownInvalidVariableN,
    CoreUnknownInvalidVariableName,
    CoreUnknownStringEscape,
    CoreUnknownVariableN,
    CoreUnknownVariableName,
    CoreUnknownVariableTypeNamed,
    CoreUnsupportedExpressionAfterValue,
    CoreUnsupportedSymbol,
    CoreValueExpected,
    CoreVariableNameAmbiguous,
    StoryCoreVariableDiagnostic,

    CoreCardFieldsPrepareFailed,
    CoreCardParticipantLineLimit,
    CoreConfirmImageReplacement,
    CoreDuplicateVariableId,
    CoreFieldOccupiedConfirmReplacement,
    CoreImageIncompatibleField,
    CoreIncompatibleCardData,
    CoreIngredientAmountMissing,
    CoreIngredientDiagnostic,
    CoreIngredientListReadFailed,
    CoreIngredientNameLimit,
    CoreIngredientQuantityExample,
    CoreIngredientQuantityPositiveInteger,
    CoreInvalidDialogueLine,
    CoreInvalidDialogueParticipant,
    CoreInvalidIngredientAmount,
    CoreInvalidResourceId,
    CoreInvalidSceneParticipant,
    CoreInvalidTextDocument,
    CoreInvalidWorldObjectImageData,
    CoreNonFiniteNumber,
    CoreObjectTypeUnfitField,
    CoreParticipantIdLimit,
    CoreRecipeAddIngredients,
    CoreRecipeIngredientListRequired,
    CoreRecipeIngredientNameAndQuantity,
    CoreRecipeListExpected,
    CoreRenpyInvalidDuplicateVariable,
    CoreRenpyNulNotAllowed,
    CoreResourceNameMissing,
    CoreTextDocumentTooLarge,
    CoreTextFileMustBeUtf8,
    CoreTooManyIngredients,
    CoreUnknownCardDataFormat,
    CoreUnsupportedCardFieldsOriginalPreserved,
    CoreUnsupportedTextCodepoint,
    CoreWorldObjectDataTooLarge,

    CoreAdaptiveDependencyInvalid,
    CoreAdaptiveSourceChanged,
    CoreAdaptiveSaveUnconfirmed,
    CoreAdaptiveFreshCardSeparate,
    CoreAdaptiveExportInvalid,
    CoreAdaptiveExportMissingWorld,
    CoreAdaptiveDependencyReference,
    CoreDeleteMapDependency,
    CoreRecipeDependencyReference,

    CoreAtlasAlreadyPopulated,
    CoreAtlasChangedReopen,
    CoreBoardChangedDragRetry,
    CoreBoardChangedLayoutRetry,
    CoreBoardLayoutConfirmFailed,
    CoreBoardMissing,
    CoreBoardReadFailed,
    CoreBuiltInCategoryDeleteForbidden,
    CoreCannotDeleteLastTextPage,
    CoreCardArrangeRejected,
    CoreCardCannotConnectToSelf,
    CoreCardChangedReopen,
    CoreCardCreationRejected,
    CoreCardCreationVerifyFailed,
    CoreCardDataTooLarge,
    CoreCardDeletionRejected,
    CoreCardDiagnostic,
    CoreCardExtraDataDamaged,
    CoreCardExtraNotObject,
    CoreCardFieldsSaveFailed,
    CoreCardLinksChangedDeleteAgain,
    CoreCardMoveModifiedOtherData,
    CoreCardMoveRejected,
    CoreCardNotCreated,
    CoreCardNotFound,
    CoreCardNotOnBoard,
    CoreCardPositionChangedRetry,
    CoreCardPositionsVerifyFailed,
    CoreCardSetChanged,
    CoreCategoryChangedRenameAgain,
    CoreCategoryDeletionRejected,
    CoreCategoryDeletionVerifyFailed,
    CoreCategoryMissing,
    CoreCategoryNameDuplicate,
    CoreCategoryNameEmpty,
    CoreCategoryObjectDeletionVerifyFailed,
    CoreCategoryRenameOnlySelectedVerifyFailed,
    CoreChapterContentDoesNotFit,
    CoreChapterDiagnostic,
    CoreChooseFieldImage,
    CoreChooseFolder,
    CoreChooseRegularImageFile,
    CoreChooseStartStoryCard,
    CoreChooseTextChapter,
    CoreChosenFolderUnavailable,
    CoreConnectionDeletionRejected,
    CoreCopiedPageInkUnsaved,
    CoreCoreDatabaseError,
    CoreCoreFileError,
    CoreCoreJsonError,
    CoreCurrentPageMissing,
    CoreDeleteConnectionWrongBoard,
    CoreDeleteDependencyBoardCard,
    CoreDeleteItemMissingOrRejected,
    CoreDeleteItemScopeChanged,
    CoreDeleteObjectCategoryScopeChanged,
    CoreDeletePageObjectDependency,
    CoreDeletedWorkspaceSetChanged,
    CoreDeletionBlockedByReferences,
    CoreDeletionModifiedUnexpectedRecords,
    CoreDependenciesDuplicateMapKey,
    CoreDependenciesRecipeInvalid,
    CoreDependenciesUnsupportedMapData,
    CoreDependencyMarkerLabel,
    CoreDependencyMoreCount,
    CoreDependencyRouteLabel,
    CoreDialogueAtLeastOneLine,
    CoreDialogueNameRequired,
    CoreDuplicateCardId,
    CoreDuplicateConnectionId,
    CoreDuplicatePageId,
    CoreExactCategoryRenameVerifyFailed,
    CoreExactCreatedObjectVerifyFailed,
    CoreExactObjectCopyVerifyFailed,
    CoreExactPageMoveVerifyFailed,
    CoreExactPageRenameVerifyFailed,
    CoreExportAnonymousMarkerInvalidWorldId,
    CoreExportBoardEdgeMissingCard,
    CoreExportBoardInvalidWorldId,
    CoreExportBoardMissingWorldObject,
    CoreExportDuplicateMarkerId,
    CoreExportDuplicateRouteId,
    CoreExportFolderCycle,
    CoreExportMapInvalidJson,
    CoreExportMapUnsupportedData,
    CoreExportMarkerInvalidWorldId,
    CoreExportMarkerMissingId,
    CoreExportMarkerMissingWorld,
    CoreExportNoTextChapters,
    CoreExportPageMissingFolder,
    CoreExportPageMissingTextPage,
    CoreExportPageMissingWorldObject,
    CoreExportPageParentNotFolder,
    CoreExportRecipeDiagnostic,
    CoreExportRecipeResourceMissing,
    CoreExportRouteInvalidWorldId,
    CoreExportRouteMissingId,
    CoreExportRouteMissingMarker,
    CoreExportRouteMissingWorld,
    CoreFolderCannotMoveIntoSelf,
    CoreImageCorruptOrDecodeLimit,
    CoreImageDimensionsReadFailed,
    CoreImageNotRegularResource,
    CoreImageOutsidePrintArea,
    CoreImageRegularFileLimit,
    CoreImageSizeMinPixel,
    CoreImageSizeSafetyLimit,
    CoreImageSupportedFormats,
    CoreImageTooLarge,
    CoreImageWrongProject,
    CoreInkChangedOtherEditor,
    CoreInkSaveVerifyFailed,
    CoreInvalidBoardCardPosition,
    CoreInvalidBoardReference,
    CoreInvalidCardCoordinates,
    CoreInvalidCardGeometry,
    CoreInvalidCardPosition,
    CoreInvalidCardSizePosition,
    CoreInvalidChainPosition,
    CoreInvalidImageDimensions,
    CoreInvalidImagePath,
    CoreInvalidImageSize,
    CoreInvalidPageData,
    CoreInvalidTextBaseline,
    CoreInvalidTextDimensions,
    CoreInvalidTextDocumentPeriod,
    CoreLayoutWrongManuscriptSnapshot,
    CoreLegacyMapDiagnostic,
    CoreLinkedCardCreationVerifyFailed,
    CoreListMarkerDoesNotFit,
    CoreListMarkerMeasureFailed,
    CoreManuscriptChanged,
    CoreMapChangeRejected,
    CoreMapDependencyReference,
    CoreMapFileAlreadyExists,
    CoreMapFileCreationVerifyFailed,
    CoreMapFileNotCreated,
    CoreMapFileNotSaved,
    CoreMarginsFiniteNonnegative,
    CoreMarginsInsufficientTextArea,
    CoreMoveIntoExistingFolderOnly,
    CoreMoveItemMissing,
    CoreMoveModifiedUnexpectedRecords,
    CoreNestedPageDeletionVerifyFailed,
    CoreNestedTableUnsupported,
    CoreNewBoardRegistrationFailed,
    CoreNewBoardVerifyFailed,
    CoreNewMapDataNotSaved,
    CoreNewNameRequired,
    CoreNoCardsSelected,
    CoreNonemptyFolderCannotBecomePage,
    CoreObjectCategoryChangedRenameAgain,
    CoreObjectChangedDragAgain,
    CoreObjectCopyCreationRejected,
    CoreObjectCopyDisappeared,
    CoreObjectCreationRejected,
    CoreObjectDeletionRejected,
    CoreObjectDeletionVerifyFailed,
    CoreObjectDisappearedCreation,
    CoreObjectDisappearedRename,
    CoreObjectDisappearedSaving,
    CoreObjectMissingCategory,
    CoreObjectNameAlreadyChanged,
    CoreObjectNameRequired,
    CoreObjectNameSaveVerifyFailed,
    CoreObjectRenameRejected,
    CoreObjectSaveRejected,
    CoreObjectSaveVerifyFailed,
    CoreObjectTypeChanged,
    CoreOnlyPageFolderConvert,
    CorePageCopyFormatUnsaved,
    CorePageCreationNotConfirmed,
    CorePageCreationRejected,
    CorePageCreationVerifyFailed,
    CorePageDeletionVerifyFailed,
    CorePageExtraDataDeleteFailed,
    CorePageListChangedDragAgain,
    CorePageMissingBoard,
    CorePageMoveRejected,
    CorePageNameOrPositionChanged,
    CorePageNumberDoesNotFit,
    CorePageNumberMarginRequired,
    CorePageNumberTooLarge,
    CorePageOrDataChangedRetryType,
    CorePageOutsideValidFolder,
    CorePageTextSaveRejected,
    CorePageToDuplicateMissing,
    CorePageTreeCycle,
    CorePageTreeCycleOrUnreachable,
    CorePageUpdateRejectedOrMissing,
    CorePaperFormatUnsaved,
    CoreParentFolderCycle,
    CoreParticipantNameEmptyOrMultiline,
    CoreProjectMustRetainOnePage,
    CoreProjectNoPages,
    CoreProjectResourceFolderUnavailable,
    CoreProjectResourceMissing,
    CoreRecoveredOriginalSaveNormally,
    CoreRecoveredPageContentVerifyFailed,
    CoreRecoveredPageCreateFailed,
    CoreRemainingTextPageVerifyFailed,
    CoreRenpyCardUnreachable,
    CoreRenpyChoiceJumpBoolean,
    CoreRenpyChoiceListExpected,
    CoreRenpyChoiceTransitionConnectionTypes,
    CoreRenpyConditionOnlyYesNo,
    CoreRenpyConnectionMissingOrNonstory,
    CoreRenpyConnectionNoSource,
    CoreRenpyContinuationMissing,
    CoreRenpyDuplicateOptions,
    CoreRenpyEmptyAmbiguousOptionLabel,
    CoreRenpyEndingOutgoingIgnored,
    CoreRenpyExactlyOneBranch,
    CoreRenpyExportRecordLimit,
    CoreRenpyFieldNotNarrativeText,
    CoreRenpyImagesNotIncluded,
    CoreRenpyInputLimit,
    CoreRenpyLegacyChoiceNormalized,
    CoreRenpyLegacyDialogueNarration,
    CoreRenpyLinkedWorldNotAutoLoaded,
    CoreRenpyNoReachableEnding,
    CoreRenpyNoninteractiveLoop,
    CoreRenpyNormalTransitionSingleLink,
    CoreRenpyOptionNoTransition,
    CoreRenpyOutgoingLinksMenu,
    CoreRenpyParticipantsNoLines,
    CoreRenpyScriptLimit,
    CoreRenpyTextFieldExpected,
    CoreRenpyTypedLinesWrongCard,
    CoreRenpyUnknownOption,
    CoreResourceImageMismatch,
    CoreRowRenameOnlySelectedVerifyFailed,
    CoreSheetNotFound,
    CoreSourceAtlasDeleted,
    CoreSourceFileNotTextPage,
    CoreSourceFolderOrderUnsaved,
    CoreSourceMapRemovedOrReassigned,
    CoreSourceNoLongerTextPage,
    CoreSourceObjectChanged,
    CoreSourcePageChanged,
    CoreSourcePageExistsSaveNormally,
    CoreSourcePageMissing,
    CoreSpaceBoardNotCreated,
    CoreTableCellNotFound,
    CoreTargetItemMissing,
    CoreTextDoesNotFitBaseline,
    CoreTooManySheets,
    CoreTwoPagesSameMap,
    CoreUnknownFirstMapMarkerFormat,
    CoreUnknownFirstSpaceMarkerFormat,
    CoreUnknownStoryConnectionType,
    CoreUnknownVariableType,
    CoreUnsupportedImageFile,
    CoreUnsupportedNamedType,
    CoreUnsupportedPageType,
    CoreUnsupportedProjectVersion,
    CoreUnsupportedTableBlock,
    CoreUnsupportedWriterWorldFile,
    CoreValidTitleFormatRequired,
    CoreVariableNameEmpty,
    CoreWorkspaceChanged,
    CoreWorkspaceChangedOrMissing,
    CoreWorkspaceCreationVerifyFailed,
    CoreWorkspaceDataDeletionRejected,
    CoreWorkspaceDeletionRejected,
    CoreWorkspaceDeletionVerifyFailed,
    CoreWorkspaceFileNotCreated,
    CoreWorkspaceFileNotSaved,
    CoreWorldObjectChangedDraftPreserved,
    CoreWorldObjectMissing,
}

#[derive(Debug,Clone,PartialEq,Eq)]
pub enum DiagnosticArg {
    Literal(String),
    Catalog(Box<DiagnosticPresentation>),
    /// Render each nested argument then concatenate with a literal separator.
    Join(Vec<DiagnosticArg>, &'static str),
    /// A typed adaptive validator error with legacy Display preserved.
    Adaptive(crate::board_adaptive::AdaptiveErrorCode),
}
#[derive(Debug,Clone,PartialEq,Eq)]
pub struct DiagnosticPresentation {
    pub code:DiagnosticCode,
    pub args:Vec<(&'static str,DiagnosticArg)>,
}
#[derive(Debug,Clone)]
pub struct ValidationMessage {
    legacy:String,
    presentation:Option<DiagnosticPresentation>,
    adaptive:Option<crate::board_adaptive::AdaptiveErrorCode>,
}
impl ValidationMessage {
    pub(crate) fn as_arg(&self)->DiagnosticArg{
        if let Some(value)=&self.presentation{return DiagnosticArg::Catalog(Box::new(value.clone()));}
        if let Some(code)=self.adaptive{return DiagnosticArg::Adaptive(code);}
        DiagnosticArg::Literal(self.legacy.clone())
    }
    pub(crate) fn localized(code:DiagnosticCode,legacy:impl Into<String>,args:Vec<(&'static str,DiagnosticArg)>)->Self{
        Self{legacy:legacy.into(),presentation:Some(DiagnosticPresentation{code,args}),adaptive:None}
    }
    pub fn presentation(&self)->Option<&DiagnosticPresentation>{self.presentation.as_ref()}
    pub fn adaptive_code(&self)->Option<crate::board_adaptive::AdaptiveErrorCode>{self.adaptive}
    pub fn as_str(&self)->&str{&self.legacy}
}
impl From<crate::board_adaptive::AdaptiveError> for ValidationMessage{
    fn from(e:crate::board_adaptive::AdaptiveError)->Self{Self{legacy:e.to_string(),presentation:None,adaptive:Some(e.0)}}
}
impl From<String> for ValidationMessage{
    fn from(legacy:String)->Self{Self{legacy,presentation:None,adaptive:None}}
}
impl From<&str> for ValidationMessage{
    fn from(legacy:&str)->Self{legacy.to_owned().into()}
}
impl Deref for ValidationMessage{type Target=str;fn deref(&self)->&str{&self.legacy}}
impl AsRef<str> for ValidationMessage{fn as_ref(&self)->&str{&self.legacy}}
impl fmt::Display for ValidationMessage{fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{f.write_str(&self.legacy)}}
impl PartialEq for ValidationMessage{fn eq(&self,other:&Self)->bool{self.legacy==other.legacy}}
impl Eq for ValidationMessage{}
impl PartialEq<&str> for ValidationMessage{fn eq(&self,other:&&str)->bool{self.legacy==*other}}
impl PartialEq<str> for ValidationMessage{fn eq(&self,other:&str)->bool{self.legacy==other}}
impl PartialEq<String> for ValidationMessage{fn eq(&self,other:&String)->bool{&self.legacy==other}}
impl From<ValidationMessage> for String{fn from(m:ValidationMessage)->Self{m.legacy}}


/// Единый тип ошибки ядра.
#[derive(Debug)]
pub enum Error {
    /// Неверные входные данные; текст сообщения предназначен для показа пользователю.
    Validation(ValidationMessage),
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
    Json(serde_json::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub(crate) fn as_arg(&self)->DiagnosticArg{
        match self{
            Self::Validation(message)=>message.as_arg(),
            Self::Sqlite(e)=>DiagnosticArg::Catalog(Box::new(DiagnosticPresentation{code:DiagnosticCode::CoreCoreDatabaseError,args:vec![("e",DiagnosticArg::Literal(e.to_string()))]})),
            Self::Io(e)=>DiagnosticArg::Catalog(Box::new(DiagnosticPresentation{code:DiagnosticCode::CoreCoreFileError,args:vec![("e",DiagnosticArg::Literal(e.to_string()))]})),
            Self::Json(e)=>DiagnosticArg::Catalog(Box::new(DiagnosticPresentation{code:DiagnosticCode::CoreCoreJsonError,args:vec![("e",DiagnosticArg::Literal(e.to_string()))]})),
        }
    }
    pub(crate) fn validation(message: impl Into<ValidationMessage>) -> Self {
        Error::Validation(message.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Validation(message) => f.write_str(message),
            Error::Sqlite(e) => write!(f, "ошибка базы данных: {e}"),
            Error::Io(e) => write!(f, "ошибка файла: {e}"),
            Error::Json(e) => write!(f, "ошибка JSON: {e}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Validation(_) => None,
            Error::Sqlite(e) => Some(e),
            Error::Io(e) => Some(e),
            Error::Json(e) => Some(e),
        }
    }
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Sqlite(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}

impl From<crate::story_play::ExpressionDiagnostic> for ValidationMessage {
    fn from(error:crate::story_play::ExpressionDiagnostic)->Self{
        use crate::story_play::ExpressionDiagnostic::*;
        use DiagnosticCode as C;
        use DiagnosticArg as A;
        let legacy=error.to_string();
        let (code,args)=match error{
            NumberRange=>(C::CoreNumberOutOfRange,vec![]),
            BooleanExpected=>(C::CoreBooleanExpected,vec![]),
            TooLong=>(C::CoreExpressionTooLong,vec![]),
            TooComplex=>(C::CoreExpressionTooComplex,vec![]),
            EscapeInvalid=>(C::CoreUnknownStringEscape,vec![]),
            UnclosedQuote=>(C::CoreUnclosedQuotes,vec![]),
            DifferentTypes=>(C::CoreComparedValuesDifferentTypes,vec![]),
            OrderingOnlyNumbers=>(C::CoreNumericComparisonOnly,vec![]),
            ClosingParenExpected=>(C::CoreClosingParenthesisExpected,vec![]),
            ValueExpected=>(C::CoreValueExpected,vec![]),
            VariableOrValueExpected=>(C::CoreExpressionAtomExpected,vec![]),
            ParenDepth=>(C::CoreExpressionDepthLimit,vec![]),
            ExtraClosingParen=>(C::CoreExtraClosingParenthesis,vec![]),
            TrailingUnsupported=>(C::CoreUnsupportedExpressionAfterValue,vec![]),
            AssignmentExpected=>(C::CoreAssignmentExpected,vec![]),
            AssignmentTypeChange=>(C::CoreAssignmentChangesVariableType,vec![]),
            NumericOps=>(C::CoreNumericAssignmentOperatorsOnly,vec![]),
            ActionOps=>(C::CoreActionAssignmentOperators,vec![]),
            InvalidNumber(value)=>(C::CoreInvalidNumber,vec![("s",A::Literal(value.to_string()))]),
            UnknownType(value)=>(C::CoreUnknownVariableTypeNamed,vec![("kind",A::Literal(value.to_string()))]),
            UnsupportedSymbol(value)=>(C::CoreUnsupportedSymbol,vec![("other",A::Literal(value.to_string()))]),
            UnknownVariableN(value)=>(C::CoreUnknownInvalidVariableN,vec![("n",A::Literal(value.to_string()))]),
            UnknownVariableName(value)=>(C::CoreUnknownInvalidVariableName,vec![("name",A::Literal(value.to_string()))]),
        };
        Self::localized(code,legacy,args)
    }
}

impl From<crate::story_play::PlayDiagnostic> for ValidationMessage {
    fn from(error:crate::story_play::PlayDiagnostic)->Self{
        use crate::story_play::PlayDiagnostic::*;
        use DiagnosticCode as C;
        use DiagnosticArg as A;
        let legacy=error.to_string();
        let (code,args)=match error{
            ExtraFieldsUnreadable=>(C::CoreCardAdditionalFieldsUnreadable,vec![]),
            DialogueUnreadable=>(C::CoreTypedDialogueLinesUnreadable,vec![]),
            EndingOutgoingIgnored=>(C::CoreStoryEndingStops,vec![]),
            MissingAction=>(C::CoreStoryActionExampleRequired,vec![]),
            MultipleOutcomes=>(C::CoreConditionResultMultipleOutcomes,vec![]),
            MissingTrue=>(C::CoreConditionYesBranchMissing,vec![]),
            MissingFalse=>(C::CoreConditionNoBranchMissing,vec![]),
            MissingJump=>(C::CoreTransitionNotAssigned,vec![]),
            NoContinuation=>(C::CoreStoryContinuationMissing,vec![]),
            SelectStart=>(C::CoreChooseStartStoryNode,vec![]),
            BranchUnavailable=>(C::CoreStoryBranchUnavailable,vec![]),
            EdgeInvalidTarget(value)=>(C::CoreStoryConnectionNotToNode,vec![("p0",A::Literal(value.to_string()))]),
            OptionNoTransition(value)=>(C::CoreStoryOptionNoTransition,vec![("opt",A::Literal(value.to_string()))]),
            AmbiguousVariable(value)=>(C::CoreVariableNameAmbiguous,vec![("p0",A::Literal(value.to_string()))]),
            InvalidVariableName(value)=>(C::CoreExpressionNameUnavailable,vec![("p0",A::Literal(value.to_string()))]),
            TransitionLimit(value)=>(C::CoreStoryStepLimit,vec![("p0",A::Literal(value.to_string()))]),
            DuplicateNode(value)=>(C::CoreDuplicateNodeNumber,vec![("p0",A::Literal(value.to_string()))]),
            DuplicateEdge(value)=>(C::CoreDuplicateConnectionNumber,vec![("p0",A::Literal(value.to_string()))]),
            ActionFailed(e)=>(C::CoreStoryActionFailed,vec![("e",Self::from(e).as_arg())]),
            ConditionFailed(e)=>(C::CoreConditionEvaluationFailed,vec![("e",Self::from(e).as_arg())]),
            VariableDiagnostic(name,e)=>(C::StoryCoreVariableDiagnostic,vec![("p0",A::Literal(name)),("e",Self::from(e).as_arg())]),
        };
        Self::localized(code,legacy,args)
    }
}
